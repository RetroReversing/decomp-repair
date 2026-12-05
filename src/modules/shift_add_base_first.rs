//! Rust-only repair: a product by `2^a + 1` (times `2^b`) written as the base-first shift-and-add `x + (x << a)`.
//!
//! m2c reads agbcc's `lsls r2, r0, #3; adds r0, r0, r2` back as `x * 9`, and gcc expands `x * 9` itself as
//! `(x << 3) + x`: the sum's first operand is the shifted copy, so the result is tied to the shift's register and the
//! loaded value ends one register round. Written `x + (x << 3)`, the sum's first operand is the value, which dies
//! there, and the result takes its register as the target's does. A 12-instruction random-number step of a GBA game
//! (`old_agbcc -mthumb-interwork -O2`, the product of a word read through a constant address): 10 -> 0 once it
//! returned the value it stores (`arm_stored_return_value`); `(x << 3) + x` (`multiply_shift_add`'s spelling) stayed
//! at 10.
//!
//! `multiply_shift_add` takes only a plain local and writes the shift first; this family takes the operand as m2c
//! writes it (a local, `*p`, `*(T *)ADDR`, `p->f`), repeats it (a plain read: never one with a call, a step or
//! `volatile`), and puts it first. One child per product. The reading of the compiler is a hypothesis; the judge
//! decides.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, py_int, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shift_add_base_first",
    families: &["shift_add_base_first"],
    needs: &["source", "name"],
    order: 22,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "shift_add_base_first";
const LIMIT: usize = 8;
const FLOAT_TYPES: &str = r"(?:f32|f64|float|double)";
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// `k` as `(2^a + 1) * 2^b` with `a >= 1`: `(a, b)`.
fn factors(k: i128) -> Option<(u32, u32)> {
    if k <= 2 {
        return None;
    }
    let low = k.trailing_zeros();
    let odd = (k >> low) - 1;
    (odd > 0 && odd & (odd - 1) == 0).then(|| (odd.ilog2(), low))
}

fn literal(k: &[char]) -> Option<i128> {
    let mut t = k.to_vec();
    while matches!(t.last(), Some('u' | 'U' | 'l' | 'L')) {
        t.pop();
    }
    if t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(&t[2..], 16);
    }
    py_int(&t, 10)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let operand = format!(
        r"\*\s*\(\s*(?P<cast>(?:(?:unsigned|signed|const)\s+)*{IDENT})\s*\*\s*\)\s*(?:{NUMBER}|{IDENT})|\*\s*{IDENT}|{IDENT}(?:\s*(?:->|\.)\s*{IDENT})*"
    );
    let product = re(&format!(r"\(\s*(?P<op>{operand})\s*\*\s*(?P<k>{NUMBER})\s*\)"));
    let (g_op, g_k, g_cast) = (product.names["op"], product.names["k"], product.names["cast"]);
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&product, clean, part.opening, part.end) {
        let op = s(group(clean, &hit, g_op));
        if op.contains("volatile") {
            continue;
        }
        if hit[2 * g_cast].is_some() && re(&format!(r"^{FLOAT_TYPES}$")).search(group(clean, &hit, g_cast), 0).is_some() {
            continue;
        }
        let float = re(&format!(r"\b{FLOAT_TYPES}\s+\**\s*{}\b", regex_word(&op)));
        if re(&format!(r"^{IDENT}$")).search(&cs(&op), 0).is_some() && float.search(&clean[..part.end], 0).is_some() {
            continue;
        }
        let Some(k) = literal(group(clean, &hit, g_k)) else { continue };
        let Some((a, b)) = factors(k) else { continue };
        let (start, end) = span(&hit, 0);
        let (os, oe) = span(&hit, g_op);
        let written = s(&source[os..oe]);
        let inner = format!("({written} + ({written} << {a}))");
        let text = if b > 0 { format!("({inner} << {b})") } else { inner };
        let child = (cs(FAMILY), edit(source, &[(start, end, cs(&text))]));
        if !out.contains(&child) {
            out.push(child);
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

/// The operand as a regex: a plain name stays a word, anything else never matches a declaration.
fn regex_word(op: &str) -> String {
    if op.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        op.to_string()
    } else {
        "\\b\\B".to_string()
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shift_add_base_first.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn writes_a_read_through_a_constant_address_first() {
        let src = "s32 f(void) {\n    s32 temp;\n    temp = (*(s32 *)0x03000B34 * 9) + 0x3FFFFFDD;\n    *(s32 *)0x03000B34 = temp;\n    return temp;\n}\n";
        assert_eq!(
            run(src),
            vec!["s32 f(void) {\n    s32 temp;\n    temp = (*(s32 *)0x03000B34 + (*(s32 *)0x03000B34 << 3)) + 0x3FFFFFDD;\n    *(s32 *)0x03000B34 = temp;\n    return temp;\n}\n"]
        );
    }

    #[test]
    fn locals_members_and_even_factors() {
        assert_eq!(run("s32 f(s32 x) {\n    return (x * 0xA);\n}\n"), vec!["s32 f(s32 x) {\n    return ((x + (x << 2)) << 1);\n}\n"]);
        assert_eq!(run("s32 f(S *p) {\n    return (p->n * 3);\n}\n"), vec!["s32 f(S *p) {\n    return (p->n + (p->n << 1));\n}\n"]);
    }

    #[test]
    fn leaves_floats_and_factors_without_a_one_step_sum() {
        assert!(run("f32 f(f32 x) {\n    return (x * 9);\n}\n").is_empty());
        assert!(run("s32 f(void) {\n    return (*(f32 *)0x03000000 * 9);\n}\n").is_empty());
        assert!(run("s32 f(s32 x) {\n    return (x * 7);\n}\n").is_empty());
        assert!(run("s32 f(s32 x) {\n    return (x * 2);\n}\n").is_empty());
        assert!(run("s32 f(s32 x) {\n    return (g() * 9);\n}\n").is_empty());
    }
}
