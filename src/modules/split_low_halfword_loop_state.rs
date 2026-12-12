//! Separate an entry guard from its loop result and narrow a proven low-halfword carrier.
//! The target performs an arithmetic right shift and a wrapping word increment,
//! including on paths whose sign bit is set and whose recurrence never reaches zero.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::jutil::{named, named_span};
use super::pattern_repairs::{re, re_m};
use super::target_guarded_record_byte_offset::{assembly_lines, plain_alias};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "split_low_halfword_loop_state";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|0|[1-9][0-9]*)";
const GUARD: &str = "temp_guard";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm", "flags"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn word(ident: &str) -> crate::pyre::Regex {
    re(&format!(r"\b{ident}\b"))
}

fn target_recurrence(asm: &[char], shift: i128, limit: i128) -> bool {
    let ops = assembly_lines(asm);
    let sequence = re(&format!(concat!(
        r"\Aaddu (?P<carrier>\$\w+),(?P<input>\$\w+),\$zero\n",
        r"sll (?P=input),(?P=input),(?:16|0x10)\nbeqz (?P=input),[^\n]+\n",
        r"addu (?P<count>\$\w+),\$zero,\$zero\n",
        r"andi (?P<next>\$\w+),(?P=carrier),(?:1|0x1)\n",
        r"bnel (?P=next),\$zero,[^\n]+\naddiu (?P=count),(?P=count),(?:1|0x1)\n",
        r"sll (?P=next),(?P=carrier),(?:16|0x10)\n",
        r"sra (?P=next),(?P=next),(?P<shift>{num})\n",
        r"bnez (?P=next),[^\n]+\naddu (?P=carrier),(?P=next),\$zero\n",
        r"jr \$ra\nslti \$v0,(?P=count),(?P<limit>{num})\Z"
    ), num = NUMBER));
    let Some(hit) = sequence.match_at(&ops, 0) else { return false };
    let g = |k| named(&sequence, &ops, &hit, k).unwrap();
    let registers = [g("carrier"), g("input"), g("count"), g("next")];
    registers.iter().enumerate().all(|(i, r)| !registers[..i].contains(r))
        && integer(g("shift")) == Some(shift)
        && integer(g("limit")) == Some(limit)
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char], flags: &[Text]) -> Vec<(Text, Text)> {
    if flags.iter().any(|f| super::wave25a_util::bad_flag(f)
        || ["-U", "-mint64", "-std=c++", "-std=gnu++"].iter().any(|p| f.starts_with(&cs(p))))
    {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let context = blank(&[header, &['\n'], source].concat());
    if !plain_alias(&context, "s32", r"(?:signed\s+)?int")
        || !plain_alias(&context, "u32", r"unsigned(?:\s+int)?")
        || !plain_alias(&context, "u16", r"unsigned\s+short(?:\s+int)?")
        || re_m(r"^[ \t]*#\s*(?:include(?:_next)?|import)\b|\\[ \t]*\n|##|\b(?:asm|__asm__|__COUNTER__|__LINE__)\b")
            .search(&context, 0).is_some()
        || word(GUARD).search(&context, 0).is_some()
    {
        return vec![];
    }

    let signature = re(&format!(r"\bs32\s+{}\s*\(\s*s32\s+(?P<input>{IDENT})\s*\)\s*\{{", string(&escape(name))));
    let head = &part.clean[..part.opening + 1];
    let Some(sig) = signature.search(head, 0) else { return vec![] };
    let input = string(named(&signature, head, &sig, "input").unwrap());
    let shape = re(&format!(concat!(
        r"\A(?P<declarations>(?:\s*(?:s32|u32)\s+{id}\s*;)+)\s*",
        r"(?P<carrier>{id})\s*=\s*{input}\s*;\s*(?P<temp>{id})\s*=\s*(?P=carrier)\s*;\s*",
        r"(?P=carrier)\s*=\s*(?P=temp)\s*;\s*(?P<count>{id})\s*=\s*0\s*;\s*",
        r"(?P<guard_set>(?P=temp))\s*=\s*\(\s*u32\s*\)\s*{input}\s*<<\s*(?:0[xX]10|16)\s*;\s*",
        r"if\s*\(\s*(?P<guard_test>(?P=temp))\s*!=\s*0\s*\)\s*\{{\s*do\s*\{{\s*",
        r"if\s*\(\s*(?P=carrier)\s*&\s*1\s*\)\s*\{{\s*",
        r"(?P<increment>(?P=count)\s*\+=\s*1)\s*;\s*\}}\s*",
        r"(?P=temp)\s*=\s*(?P<step>\(\s*u32\s*\)\s*\(\s*\(\s*s32\s*\)\s*",
        r"\(\s*\(\s*u32\s*\)\s*(?P=carrier)\s*<<\s*(?P<left>0[xX]10|16)\s*\)\s*>>\s*(?P<right>{num})\s*\))\s*;\s*",
        r"(?P=carrier)\s*=\s*(?P<copy>\(\s*s32\s*\)\s*(?P=temp))\s*;\s*",
        r"\}}\s*while\s*\(\s*(?P=temp)\s*!=\s*0\s*\)\s*;\s*\}}\s*",
        r"return\s+(?P=count)\s*<\s*(?P<limit>{num})\s*;\s*\Z"
    ), id=IDENT, input=input, num=NUMBER));
    let Some(end) = super::pattern_repairs::close(&part.clean, part.opening, '{', '}') else { return vec![] };
    let base = part.opening + 1;
    let body = &part.clean[base..end - 1];
    let Some(hit) = shape.match_at(body, 0) else { return vec![] };
    let g = |key| named(&shape, body, &hit, key).unwrap();
    let span = |key| named_span(&shape, &hit, key).unwrap();
    let (carrier, temp, count) = (string(g("carrier")), string(g("temp")), string(g("count")));
    let names = [input.as_str(), &carrier, &temp, &count];
    if names.iter().enumerate().any(|(i, n)| names[..i].contains(n))
        || re_m(r"^[ \t]*#[^\n]*").find_all(&context).iter().any(|m| {
            let line = &context[m[0].unwrap()..m[1].unwrap()];
            names.iter().any(|n| word(n).search(line, 0).is_some())
                || re(r"^\s*#\s*(?:define|undef)\s+(?:s32|u32|u16)\b").search(line, 0).is_some()
        })
        || !integer(g("right")).zip(integer(g("limit"))).is_some_and(|(r, k)| {
            (17..=31).contains(&r) && (0..=32767).contains(&k) && target_recurrence(asm, r, k)
        })
    {
        return vec![];
    }

    let decls = g("declarations");
    let decl = |ty, ident: &str| {
        let pattern = re_m(&format!(r"^([ \t]*)({ty})\s+{ident}\s*;[ \t]*"));
        let fits = pattern.find_all(decls);
        let [d] = fits.as_slice() else { return None };
        if word(ident).find_all(decls).len() != 1 {
            return None;
        }
        let indent = string(&decls[d[2]?..d[3]?]);
        Some((d[4]?, d[5]?, d[1]?, indent))
    };
    let Some((temp_start, temp_end, decl_end, indent)) = decl("u32", &temp) else { return vec![] };
    let Some((carrier_start, carrier_end, _, _)) = decl("s32", &carrier) else { return vec![] };
    if decl("s32", &count).is_none() || word(&input).search(decls, 0).is_some() {
        return vec![];
    }

    let replacement = |key, value: Text| {
        let (a, b) = span(key);
        (base + a, base + b, value)
    };
    let next = format!("(s32) ((u32){carrier} << {}) >> {}", string(g("left")), string(g("right")));
    let increment = format!("{count} = (s32)((u32){count} + 1U)");
    vec![(cs(FAMILY), edit(source, &[
        (base + temp_start, base + temp_end, cs("s32")),
        (base + carrier_start, base + carrier_end, cs("u16")),
        (base + decl_end, base + decl_end, cs(&format!("\n{indent}u32 {GUARD};"))),
        replacement("guard_set", cs(GUARD)),
        replacement("guard_test", cs(GUARD)),
        replacement("step", cs(&next)),
        replacement("copy", cs(&temp)),
        replacement("increment", cs(&increment)),
    ]))]
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "split_low_halfword_loop_state.variants" {
        return None;
    }
    let flags: Vec<_> = args.get(4).map(|f| items(f).into_iter().map(text).collect()).unwrap_or_default();
    let out = variants(&text(args[0]), &text(args[1]), &text(args[2]), &text(args[3]), &flags);
    Some(list(&out, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed int s32; typedef unsigned int u32; typedef unsigned short u16;";
    const SOURCE: &str = "s32 f(s32 input) {
    u32 result;
    s32 count;
    s32 state;
    state = input;
    result = state;
    state = result;
    count = 0;
    result = (u32)input << 16;
    if (result != 0) {
        do {
            if (state & 1) {
                count += 1;
            }
            result = (u32)((s32)((u32)state << 16) >> 17);
            state = (s32)result;
        } while (result != 0);
    }
    return count < 6;
}
";
    const ASM: &str = "addu $v1,$a0,$zero
sll $a0,$a0,16
beqz $a0,end
addu $a1,$zero,$zero
andi $v0,$v1,1
bnel $v0,$zero,step
addiu $a1,$a1,1
sll $v0,$v1,16
sra $v0,$v0,17
bnez $v0,resume
addu $v1,$v0,$zero
jr $ra
slti $v0,$a1,6
";

    #[test]
    fn splits_the_guard_and_uses_a_wrapping_increment() {
        let found = variants(&cs(SOURCE), &cs("f"), &cs(HEADER), &cs(ASM), &[]);
        assert_eq!(found.len(), 1);
        let child = string(&found[0].1);
        assert!(child.contains("s32 result;\n    u32 temp_guard;"));
        assert!(child.contains("u16 state;"));
        assert!(child.contains("if (temp_guard != 0)"));
        assert!(child.contains("count = (s32)((u32)count + 1U);"));
        assert!(child.contains("result = (s32) ((u32)state << 16) >> 17;\n            state = result;"));
    }

    #[test]
    fn requires_a_pure_low_halfword_recurrence_and_arithmetic_target_shift() {
        for source in [
            SOURCE.replace("state & 1", "state & 0x10000"),
            SOURCE.replace("state = result;\n    count", "escape(&state);\n    state = result;\n    count"),
            SOURCE.replace("while (result != 0)", "while (state != 0 && record(state))"),
            SOURCE.replace("return count < 6;", "return state < 6;"),
        ] {
            assert!(variants(&cs(&source), &cs("f"), &cs(HEADER), &cs(ASM), &[]).is_empty(), "{source}");
        }
        let logical_shift = ASM.replace("sra $v0", "srl $v0");
        assert!(variants(&cs(SOURCE), &cs("f"), &cs(HEADER), &cs(&logical_shift), &[]).is_empty());
    }

    #[test]
    fn preserves_all_low_halfwords_and_the_negative_fixed_point() {
        for low in 0..=u16::MAX {
            let mut wide = ((0xABCD_u32 << 16) | u32::from(low)) as i32;
            let mut narrow = low;
            assert_eq!(((wide as u32) << 16) != 0, low != 0);
            if low == 0 {
                continue;
            }
            for _ in 0..16 {
                assert_eq!(wide & 1, i32::from(narrow & 1));
                wide = (((wide as u32) << 16) as i32) >> 17;
                let next = ((u32::from(narrow) << 16) as i32) >> 17;
                assert_eq!(wide, next);
                narrow = next as u16;
                if wide == 0 {
                    break;
                }
            }
            assert_eq!(wide, if low & 0x8000 == 0 { 0 } else { -1 });
        }
        assert_eq!((i32::MAX as u32).wrapping_add(1) as i32, i32::MIN);
    }
}
