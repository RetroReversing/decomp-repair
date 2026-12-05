//! Stage the biased signed-halfword record offset ahead of its O32 base.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "biased_halfword_stride_chain";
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

fn target_supports(asm: &[char], symbol: &str, bias: i128) -> bool {
    let assembly: String = asm.iter().collect();
    let lines = assembly
        .lines()
        .map(|line| {
            let line = line.trim();
            line.strip_prefix("/*")
                .and_then(|row| row.split_once("*/"))
                .map_or(line, |(_, instruction)| instruction.trim())
        })
        .collect::<Vec<_>>()
        .join("\n");
    let lines = cs(&lines);
    let shape = re_m(&format!(
        concat!(
            r"^lui[ \t]+(?P<record>\$\w+),[ \t]*%hi\({symbol}\)\n",
            r"addiu[ \t]+(?P=record),[ \t]*(?P=record),[ \t]*%lo\({symbol}\)\n",
            r"lh[ \t]+(?!(?P=record)\b)(?P<index>\$\w+),[ \t]*(?:0x)?0\((?P=record)\)\n",
            r"sll[ \t]+(?!(?P=index)\b)(?P<off>\$\w+),[ \t]*(?P=index),[ \t]*(?:0x)?2\n",
            r"addu[ \t]+(?P=off),[ \t]*(?P=off),[ \t]*(?P=index)\n",
            r"sll[ \t]+(?P=off),[ \t]*(?P=off),[ \t]*(?:0x)?4\n",
            r"addu[ \t]+(?P=off),[ \t]*(?P=off),[ \t]*(?P=index)\n",
            r"sll[ \t]+(?P=off),[ \t]*(?P=off),[ \t]*(?:0x)?4\n",
            r"addiu[ \t]+(?P=off),[ \t]*(?P=off),[ \t]*(?P<bias>{n})\n",
            r"lh[ \t]+\$\w+,[ \t]*-?{n}\((?P=record)\)\n",
            r"j[ \t]+\S+\n",
            r"addu[ \t]+(?!(?P=off)\b)(?P<base>\$\w+),[ \t]*(?P=off),[ \t]*(?P=base)$"
        ),
        symbol = symbol,
        n = NUMBER,
    ));
    shape
        .find_all(&lines)
        .into_iter()
        .any(|hit| integer(group(&lines, &hit, shape.names["bias"])) == Some(bias))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let site = re_m(&format!(
        concat!(
            r"^([ \t]*)({i})\s*=\s*\(\s*(\(\s*\*\s*\(\s*s16\s*\*\s*\)\s*",
            r"\(\s*\(\s*s8\s*\*\s*\)\s*&({i})\s*\+\s*0\s*\)\s*\))",
            r"\s*\*\s*(?:0[xX]510|1296)\s*\)\s*\+\s*({n})\s*\+\s*({i})\s*;"
        ),
        i = IDENT,
        n = NUMBER,
    ));
    let body = part.body();
    let hits = site.find_all(body);
    let [hit] = hits.as_slice() else {
        return vec![];
    };
    let get = |i| group(body, hit, i).iter().collect::<String>();
    let (indent, dest, read, symbol, base) = (get(1), get(2), get(3), get(4), get(6));
    let Some(bias) = integer(group(body, hit, 5)).filter(|n| (0..=32767).contains(n)) else {
        return vec![];
    };
    let (start, end) = span(hit, 0);
    let body_offset = part.opening + 1;
    if body[start..end] != source[body_offset + start..body_offset + end] || dest == base {
        return vec![];
    }
    let pointer = |name| {
        let declaration = re(&format!(r"(?m)^[ \t]*void[ \t]*\*[ \t]*{name}[ \t]*;"));
        let hits = declaration.find_all(body);
        let [hit] = hits.as_slice() else { return false };
        let at = span(hit, 0).0;
        let prefix = &body[..at];
        at < start
            && prefix.iter().filter(|&&c| c == '{').count()
                == prefix.iter().filter(|&&c| c == '}').count()
    };
    if !pointer(&dest) || !pointer(&base) || !target_supports(asm, &symbol, bias) {
        return vec![];
    }

    let fresh = |stem| {
        (0..)
            .map(|i| format!("{stem}_{i}"))
            .find(|x| re(&format!(r"\b{x}\b")).search(source, 0).is_none())
            .unwrap()
    };
    let index = fresh("record_index");
    let off = fresh("record_offset");
    // The original signed halfword calculation fits in a word. The
    // unsigned arithmetic preserves address bits on the O32 target.
    let text = format!(
        "{indent}{{ u32 {index} = (u32){read}; u32 {off} = (((((({index} << 2) + {index}) << 4) + {index}) << 4) + {bias}U); {dest} = (void *)({off} + (u32){base}); }}"
    );
    vec![(
        cs(FAMILY),
        edit(
            source,
            &[(body_offset + start, body_offset + end, cs(&text))],
        ),
    )]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "biased_halfword_stride_chain.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(asm)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = "extern s16 index_pair;
void update(void) {
    void *base;
    void *next;
    base = current_base();
    next = ((*(s16 *)((s8 *)&index_pair + 0)) * 0x510) + 0xA8 + base;
    use(next);
}";

    const ASM: &str = "lui $a0, %hi(index_pair)
addiu $a0, $a0, %lo(index_pair)
lh $v1, 0($a0)
sll $v0, $v1, 2
addu $v0, $v0, $v1
sll $v0, $v0, 4
addu $v0, $v0, $v1
sll $v0, $v0, 4
addiu $v0, $v0, 0xa8
lh $v1, -24($a0)
j .Lnext
addu $a1, $v0, $a1";

    #[test]
    fn stages_one_signed_index_read_and_the_biased_offset() {
        let children = variants(&cs(SOURCE), &cs("update"), &cs(ASM));
        assert_eq!(children.len(), 1);
        let source = children[0].1.iter().collect::<String>();
        assert_eq!(source.matches("(s8 *)&index_pair").count(), 1);
        assert!(source.contains("+ 168U); next = (void *)(record_offset_0 + (u32)base);"));
    }

    #[test]
    fn needs_a_signed_read_and_matching_relocation_and_bias() {
        assert!(variants(
            &cs(SOURCE),
            &cs("update"),
            &cs(&ASM.replace("index_pair", "other_index"))
        )
        .is_empty());
        assert!(variants(
            &cs(SOURCE),
            &cs("update"),
            &cs(&ASM.replace("0xa8", "0xa4"))
        )
        .is_empty());
        assert!(variants(
            &cs(&SOURCE.replace("*(s16 *)", "*(u16 *)")),
            &cs("update"),
            &cs(ASM)
        )
        .is_empty());
    }
}
