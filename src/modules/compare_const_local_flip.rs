//! Hoist a nonzero integer literal in an equality compare into a local on the left side.
//!
//! Hypothesis (IDO source is unavailable): under IDO 5.3 `-O2`, comparing a local
//! against a nonzero integer literal (`t != 0xFFFF` or `0xFFFF != t`) canonicalizes
//! the branch with the local first (`beql $v1, $s6`). Declaring an initialized `s32`
//! local for the constant and placing it on the left (`cmp_const0 != t`) makes both
//! operands locals and flips the branch operand order (`beql $s6, $v1`).
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, span};
use super::sentinel_local_repairs::value;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "compare_const_local_flip";
const LIMIT: usize = 8;
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 435,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "if" | "else"
            | "while"
            | "for"
            | "do"
            | "switch"
            | "case"
            | "return"
            | "sizeof"
            | "goto"
            | "break"
            | "continue"
    )
}

fn fresh(source: &[char], stem: &str) -> String {
    let mut index = 0;
    while re(&format!(r"\b{stem}{index}\b")).search(source, 0).is_some() {
        index += 1;
    }
    format!("{stem}{index}")
}

fn ok_left(clean: &[char], pos: usize) -> bool {
    let mut i = pos;
    while i > 0 && clean[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    if i == 0 {
        return false;
    }
    match clean[i - 1] {
        '(' | '!' | '?' | ':' | ',' | ';' => true,
        '=' => i < 2 || !matches!(clean[i - 2], '=' | '!' | '<' | '>'),
        '&' => i >= 2 && clean[i - 2] == '&',
        '|' => i >= 2 && clean[i - 2] == '|',
        _ => false,
    }
}

fn ok_right(clean: &[char], pos: usize) -> bool {
    let mut i = pos;
    while i < clean.len() && clean[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= clean.len() {
        return false;
    }
    match clean[i] {
        ')' | '?' | ':' | ',' | ';' => true,
        '&' => i + 1 < clean.len() && clean[i + 1] == '&',
        '|' => i + 1 < clean.len() && clean[i + 1] == '|',
        _ => false,
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let lit = format!(r"(?:\(\s*-\s*{NUMBER}\s*\)|-\s*{NUMBER}|{NUMBER})");
    let pat = re(&format!(r"\b({IDENT})\s*(==|!=)\s*({lit})(?![\w.])"));
    let opening = part.opening + 1;
    let local = fresh(source, "cmp_const");
    let mut children = Vec::new();

    for hit in finditer(&pat, clean, opening, part.end) {
        let (whole_lo, whole_hi) = span(&hit, 0);
        if !ok_left(clean, whole_lo) || !ok_right(clean, whole_hi) {
            continue;
        }
        let lhs_chars = group(clean, &hit, 1);
        let lhs: String = lhs_chars.iter().collect();
        if is_keyword(&lhs) {
            continue;
        }
        let op: String = group(clean, &hit, 2).iter().collect();
        let lit_chars = group(clean, &hit, 3);
        if lit_chars.iter().any(|&c| matches!(c, 'u' | 'U' | 'l' | 'L')) {
            continue;
        }
        let Some(v) = value(lit_chars) else {
            continue;
        };
        if v == 0 || v < i32::MIN as i128 || v > i32::MAX as i128 {
            continue;
        }
        let lit_str: String = lit_chars.iter().collect();
        let decl = format!("\n    s32 {local} = {lit_str};");
        let replacement = format!("{local} {op} {lhs}");
        let child = edit(
            source,
            &[
                (opening, opening, cs(&decl)),
                (whole_lo, whole_hi, cs(&replacement)),
            ],
        );
        children.push((cs(FAMILY), child));
        if children.len() >= LIMIT {
            break;
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name_arg] = args else {
        return None;
    };
    (name == "compare_const_local_flip.variants").then(|| {
        list(&variants(&text(source), &text(name_arg)), |(family, child)| {
            tuple(&[s(family), s(child)])
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hoists_nonzero_compare_literal_to_left_local() {
        let source = concat!(
            "s32 f(u16 *p) {\n",
            "    s32 t;\n",
            "    t = *p;\n",
            "    if (t != 0xFFFF && t != 0) {\n",
            "        return t;\n",
            "    }\n",
            "    return 0xFFFF;\n",
            "}\n",
        );
        let out = variants(&cs(source), &cs("f"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, cs(FAMILY));
        let got: String = out[0].1.iter().collect();
        assert!(got.contains("s32 cmp_const0 = 0xFFFF;"));
        assert!(got.contains("if (cmp_const0 != t && t != 0)"));
    }

    #[test]
    fn skips_zero_unsigned_and_compound_expressions() {
        for source in [
            "s32 f(s32 t) {\n    if (t == 0) return 1;\n    return 0;\n}\n",
            "s32 f(s32 t) {\n    if (t == 0xFFFFU) return 1;\n    return 0;\n}\n",
            "s32 f(s32 a, s32 b) {\n    if (a + b == 5) return 1;\n    return 0;\n}\n",
            "s32 f(s32 *p) {\n    if (p->x == 5) return 1;\n    return 0;\n}\n",
        ] {
            assert!(variants(&cs(source), &cs("f")).is_empty(), "unexpected match for:\n{source}");
        }
    }
}
