//! Stage an unsigned-byte index for a target-evidenced 1296-byte address add.
//! A signed word carries the bytes through the multiply before the unsigned O32 sum.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "biased_byte_stride_chain";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn target_supports(asm: &[char], field: i128, bias: i128, shared_base: bool) -> bool {
    let insns = super::target_call_arity_repairs::instructions(asm);
    let mut lines = String::new();
    for (op, args) in insns {
        lines.push_str(&op);
        lines.push(' ');
        lines.extend(args);
        lines.push('\n');
    }
    let lines = cs(&lines);
    let witness = re_m(&format!(
        concat!(
            r"^lbu (?P<index>\$\w+),\s*(?P<field>{n})\((?P<source>\$\w+)\)\n",
            r"sll (?P<off>\$\w+),\s*(?P=index),\s*(?:0x)?2\n",
            r"addu (?P=off),\s*(?P=off),\s*(?P=index)\n",
            r"sll (?P=off),\s*(?P=off),\s*(?:0x)?4\n",
            r"addu (?P=off),\s*(?P=off),\s*(?P=index)\n",
            r"sll (?P=off),\s*(?P=off),\s*(?:0x)?4\n",
            r"addiu (?P=off),\s*(?P=off),\s*(?P<bias>{n})\n",
            r"addu \$s[0-7],\s*(?P=off),\s*(?P<base>\$\w+)$"
        ),
        n = NUMBER,
    ));
    witness.find_all(&lines).iter().any(|hit| {
        let capture = |key| group(&lines, hit, witness.names[key]);
        integer(capture("field")) == Some(field)
            && integer(capture("bias")) == Some(bias)
            && (capture("source") == capture("base")) == shared_base
            && capture("index") != capture("off")
            && capture("off") != capture("base")
    })
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    let site = re_m(&format!(
        concat!(
            r"^(?P<indent>[ \t]*)(?P<dest>{i})\s*=\s*\(\s*\(\s*",
            r"(?P<read>\(\s*\*\s*\(\s*\(\s*u8\s*\*\s*\)\s*",
            r"\(\s*\(\s*\(\s*char\s*\*\s*\)\s*(?P<source>{i})\s*\)\s*\+\s*(?P<field>{n})\s*\)\s*\)\s*\))",
            r"\s*\*\s*(?:0[xX]510|1296)\s*\)\s*\+\s*(?P<bias>{n})\s*\)\s*\+\s*(?P<base>{i})\s*;"
        ),
        i = IDENT,
        n = NUMBER,
    ));
    let fresh = |stem| {
        (0..)
            .map(|i| format!("{stem}_{i}"))
            .find(|x| re(&format!(r"\b{x}\b")).search(source, 0).is_none())
            .unwrap()
    };
    let index_name = fresh("stride_index");
    let offset_name = fresh("stride_offset");
    let mut edits = vec![];
    for hit in site.find_all(body) {
        let get = |key| group(body, &hit, site.names[key]);
        let word = |key| get(key).iter().collect::<String>();
        let small = |key| integer(get(key)).filter(|n| (0..=32767).contains(n));
        let (Some(field), Some(bias)) = (small("field"), small("bias")) else { continue };
        let (dest, base) = (word("dest"), word("base"));
        let (start, end) = span(&hit, 0);
        let at = part.opening + 1;
        let prefix = &body[..start];
        let destination = re_m(&format!(r"^[ \t]*void\s*\*\s*{dest}\s*;"));
        let base_decl = re_m(&format!(r"^[ \t]*(?:unsigned\s+char|u8)\s*\*\s*{base}\b"));
        if dest == base
            || destination.find_all(prefix).len() != 1
            || base_decl.find_all(prefix).len() != 1
            || body[start..end] != source[at + start..at + end]
            || !target_supports(asm, field, bias, get("source") == get("base"))
        {
            continue;
        }
        // A byte input keeps the signed times-five and left-shift stages within s32.
        let replacement = format!(
            "{}{{ s32 {index_name} = {}; u32 {offset_name} = (({index_name} * 5) << 4) + {index_name}; \
             {offset_name} = ({offset_name} << 4) + {bias}; {dest} = (void *)((u32){offset_name} + (u32){base}); }}",
            word("indent"),
            word("read")
        );
        edits.push((at + start, at + end, cs(&replacement)));
    }
    if edits.is_empty() || edits.len() > 4 {
        return vec![];
    }
    let mut out = vec![(cs(FAMILY), edit(source, &edits))];
    if edits.len() > 1 {
        out.extend(edits.iter().map(|e| (cs(FAMILY), edit(source, std::slice::from_ref(e)))));
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else { return None };
    if name != "biased_byte_stride_chain.variants" {
        return None;
    }
    Some(list(&variants(&text(source), &text(function), &text(asm)), |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = "void f(void) {
  void *target;
  unsigned char *base = records;
  target = (((*((u8 *) (((char *) base) + 12))) * 1296) + 20) + base;
  use(target);
}";
    const ASM: &str = "lbu $a0, 12($a1)
sll $v0, $a0, 2
addu $v0, $v0, $a0
sll $v0, $v0, 4
addu $v0, $v0, $a0
sll $v0, $v0, 4
addiu $v0, $v0, 20
addu $s2, $v0, $a1";

    #[test]
    fn stages_bounded_byte_arithmetic_with_offset_first() {
        let result = variants(&cs(SOURCE), &cs("f"), &cs(ASM));
        assert_eq!(result.len(), 1);
        let updated: String = result[0].1.iter().collect();
        assert!(updated.contains("u32 stride_offset_0 = ((stride_index_0 * 5) << 4) + stride_index_0;"));
        assert!(updated.contains("target = (void *)((u32)stride_offset_0 + (u32)base);"));
    }

    #[test]
    fn rejects_signed_input_and_other_target_layouts() {
        assert!(variants(&cs(&SOURCE.replace("u8 *", "s8 *")), &cs("f"), &cs(ASM)).is_empty());
        assert!(variants(&cs(SOURCE), &cs("f"), &cs(&ASM.replace("$s2, $v0, $a1", "$s2, $a1, $v0"))).is_empty());
        assert!(variants(&cs(SOURCE), &cs("f"), &cs(&ASM.replace("12($a1)", "12($v1)"))).is_empty());
    }
}
