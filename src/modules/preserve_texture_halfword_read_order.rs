//! Preserve the source order of two independent packed texture-coordinate reads.
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "preserve_texture_halfword_read_order";
const FIELD_ACCESS: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 124,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn target_has_triplet(asm: &[char]) -> bool {
    let loads = super::target_call_arity_repairs::instructions(asm);
    let operands = re(r"^\$\w+,\s*(?:0x)?([024])\((\$\w+)\)$");
    loads.windows(3).any(|window| {
        let mut base = None;
        window
            .iter()
            .zip(['4', '2', '0'])
            .all(|((opcode, args), offset)| {
                if opcode != "lhu" {
                    return false;
                }
                let Some(hit) = operands.match_at(args, 0) else {
                    return false;
                };
                let register = group(args, &hit, 2);
                group(args, &hit, 1) == [offset] && *base.get_or_insert(register) == register
            })
    })
}

fn unpacked(source: &[char], local: &[char]) -> bool {
    let word: String = local.iter().collect();
    ["(?:>>\\s*8)", "(?:&\\s*(?:0[xX][fF]{2}|255))"]
        .iter()
        .all(|op| {
            re(&format!(r"\b{word}\s*{op}\s*\)\s*\*\s*(?:0[xX]10|16)\b"))
                .search(source, 0)
                .is_some()
        })
}

pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    asm: &[char],
) -> Vec<(Text, Text)> {
    if !contains(source, "M2C_FIELD") || !contains(source, "const u16") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let context = [
        &clean[..part.opening],
        &['\n'],
        &super::csource::blank(header),
    ]
    .concat();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b")
            .search(&context, 0)
            .is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bu16\s*;")
            .search(&context, 0)
            .is_some()
        || scalar(&cs("u16"), &context, Some(&cs("mips")), &[]) != Some((16, false))
        || !target_has_triplet(asm)
    {
        return vec![];
    }

    let definitions =
        re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b[^\r\n]*")).find_all(&context);
    let mut fields = definitions
        .iter()
        .filter(|hit| group(&context, hit, 1) == cs("M2C_FIELD"));
    if !fields
        .next()
        .is_some_and(|hit| group(&context, hit, 0) == cs(FIELD_ACCESS))
        || fields.next().is_some()
    {
        return vec![];
    }
    let macros: BTreeSet<_> = definitions
        .iter()
        .map(|hit| group(&context, hit, 1))
        .filter(|&word| word != cs("M2C_FIELD"))
        .collect();
    let words = re(IDENT);
    let statements = re_m(&format!(
        concat!(
            r"^[ \t]*{id}\s*=\s*({id})\s*\[\s*2\s*\]\s*;",
            r"(?:\s*{id}\s*=\s*\(\({id}\s*(?:>>\s*8|&\s*0xFF)\)\s*\*\s*0x10\);){{0,2}}",
            r"\s*({id})\s*=\s*(\1\s*\[\s*1\s*\])\s*;",
            r"\s*{id}\s*=\s*{id}\s*;",
            r"\s*{id}\s*=\s*M2C_FIELD\(\(\(\(\1\[\s*-1\s*\]\s*&\s*0xFFF\)\s*\*\s*8\)\s*\+\s*{id}\),\s*u16\s*\*,\s*6\);",
            r"\s*{id}\s*=\s*\(u16\)\s*\(\(u32\)\s*\({id}\s*&\s*0xF800\)\s*>>\s*8\);",
            r"\s*{id}\s*=\s*\1\s*\[\s*-2\s*\]\s*;",
            r"\s*({id})\s*=\s*(\1\s*\[\s*0\s*\])\s*;",
        ),
        id = IDENT
    ));
    let mut out = Vec::new();
    for hit in finditer(&statements, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        let base = group(clean, &hit, 1);
        let first = group(clean, &hit, 2);
        let second = group(clean, &hit, 4);
        if first == second
            || !matches!(
                super::pattern_repairs::rstrip(&clean[..start]).last(),
                Some(';' | '{')
            )
            || !declared(&part, base, start, header)
                .is_some_and(|(ty, ptr)| ty == cs("const u16") && ptr == ['*'])
            || words
                .find_all(&clean[start..end])
                .iter()
                .any(|word| macros.contains(group(&clean[start..end], word, 0)))
            || source[start..end] != clean[start..end]
        {
            continue;
        }
        let rest = &clean[end..part.end.min(end + 1000)];
        let rest = rest
            .split(|c| matches!(c, '{' | '}' | ':'))
            .next()
            .unwrap_or_default();
        if !unpacked(rest, first) || !unpacked(rest, second) {
            continue;
        }
        // Qualify the two actual reads together. Either read on its own
        // leaves their relative order up to the compiler.
        let changes = [3, 5].map(|i| {
            let (lo, hi) = span(&hit, i);
            (
                lo,
                hi,
                [cs("*(const volatile u16 *)&").as_slice(), &source[lo..hi]].concat(),
            )
        });
        out.push((cs(FAMILY), edit(source, &changes)));
        if out.len() == 8 {
            break;
        }
    }
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header, asm] = args else {
        return None;
    };
    if method != "preserve_texture_halfword_read_order.variants" {
        return None;
    }
    let children = variants(&text(source), &text(function), &text(header), &text(asm));
    Some(list(&children, |(family, candidate)| {
        tuple(&[s(family), s(candidate)])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "lhu $v1, 0x4($s1)\nlhu $a0, 0x2($s1)\nlhu $a1, 0x0($s1)\n";
    const HEADER: &str = "typedef unsigned short u16; typedef unsigned int u32; typedef char s8;";
    const READS: &str = r#"
    last = words[2];
    left = words[1];
    sheet = index;
    tint = M2C_FIELD((((words[-1] & 0xFFF) * 8) + table), u16 *, 6);
    red = (u16) ((u32) (tint & 0xF800) >> 8);
    face = words[-2];
    right = words[0];
    sx = ((left >> 8) * 0x10);
    tx = ((left & 0xFF) * 0x10);
    sy = ((right >> 8) * 0x10);
    ty = ((right & 0xFF) * 0x10);
"#;

    fn propose(body: &str, asm: &str) -> Vec<String> {
        let source = format!(
            "{FIELD_ACCESS}\nvoid draw(const u16 *words) {{\n\
            u16 last, left, right, sheet, index, tint, red, face, sx, tx, sy, ty;\n\
            u32 table;\n{body}\n}}"
        );
        variants(&cs(&source), &cs("draw"), &cs(HEADER), &cs(asm))
            .iter()
            .map(|(_, result)| result.iter().collect())
            .collect()
    }

    #[test]
    fn qualifies_each_sibling_independently() {
        let body = format!("if (index) {{{READS}}} else {{{READS}}}");
        let children = propose(&body, ASM);
        assert_eq!(children.len(), 2);
        for child in &children {
            assert_eq!(child.matches("*(const volatile u16 *)&").count(), 2);
            assert!(child.contains("left = *(const volatile u16 *)&words[1];"));
            assert!(child.contains("right = *(const volatile u16 *)&words[0];"));
        }
        assert_ne!(children[0], children[1]);
    }

    #[test]
    fn requires_the_target_load_order_and_the_coordinate_uses() {
        assert!(propose(READS, &ASM.replace("0x2", "0x0")).is_empty());
        assert!(propose(READS, &ASM.replace("$a1, 0x0($s1)", "$a1, 0x0($s0)")).is_empty());
        assert!(propose(&READS.replace("right >> 8", "left >> 8"), ASM).is_empty());
    }

    #[test]
    fn skips_intervening_calls_and_writes() {
        for changed in [
            "sheet = read(index);",
            "*palette = index;",
            "if (index) sheet = index;",
        ] {
            assert!(propose(&READS.replace("sheet = index;", changed), ASM).is_empty());
        }
    }
}
