//! Rust-only repair: m2c's `if (A || (v = K1, B)) { v = K2; }` written as the if/else it came from,
//! `if (A || B) { v = K2; } else { v = K1; }`.
//!
//! m2c cannot say "v is K1 unless the condition holds", so it plants the K1 store inside the condition as a comma
//! expression on the arm that runs last. The two spellings are the same program, but IDO fills the delay slot of the
//! first branch with the K1 load only when the else arm exists (the target shows `K1` in that delay slot and a `b` to
//! the join). Case: an N64 character-menu initialiser (IDO 7.1 -O2) where `var_a1 = 0x6A` sat in the comma; the
//! rewrite took it from 100 to 0 once the temporaries were folded.
//!
//! The rewrite requires the body to be exactly one assignment to the same variable and no `else`, which is what makes
//! the two forms equal for every operand position of the `||` chain.
use super::aero_text::{indent_of, is_ident, match_close, skip_ws, split_top, text, trim_span};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "comma_assign_else_arm",
    families: &["comma_assign_else_arm"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "comma_assign_else_arm";

/// `v = K` as (v, K) when `t[a..b]` is exactly an assignment of a plain value.
fn assignment(t: &[char], a: usize, b: usize) -> Option<(String, String)> {
    let (a, b) = trim_span(t, a, b);
    let s = text(t, a, b);
    let eq = s.find('=')?;
    if s[eq + 1..].starts_with('=') || s[..eq].ends_with(['!', '<', '>', '=']) {
        return None;
    }
    let (v, k) = (s[..eq].trim(), s[eq + 1..].trim());
    let simple = !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    (is_ident(v) && simple).then(|| (v.to_string(), k.to_string()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    for m in finditer(&re(r"\bif\s*\("), clean, part.opening, part.end) {
        let (start, open) = (m[0].unwrap(), m[1].unwrap() - 1);
        let Some(close) = match_close(clean, open) else { continue };
        let brace = skip_ws(clean, close + 1);
        if clean.get(brace) != Some(&'{') {
            continue;
        }
        let Some(bend) = match_close(clean, brace) else { continue };
        let after = skip_ws(clean, bend + 1);
        if text(clean, after, (after + 4).min(clean.len())) == "else" {
            continue;
        }
        // the whole body is one `v = K2;`
        let (ba, bb) = trim_span(clean, brace + 1, bend);
        if bb <= ba || clean[bb - 1] != ';' {
            continue;
        }
        let Some((v, _)) = assignment(clean, ba, bb - 1) else { continue };
        for (a, b) in split_top(clean, open + 1, close, "||") {
            let (a, b) = trim_span(clean, a, b);
            if b <= a + 2 || clean[a] != '(' || match_close(clean, a) != Some(b - 1) {
                continue;
            }
            let commas = split_top(clean, a + 1, b - 1, ",");
            if commas.len() != 2 {
                continue;
            }
            let Some((cv, k1)) = assignment(clean, commas[0].0, commas[0].1) else { continue };
            if cv != v {
                continue;
            }
            let (ra, rb) = trim_span(clean, commas[1].0, commas[1].1);
            let rest = text(clean, ra, rb);
            let operand = if clean[ra] == '(' && match_close(clean, ra) == Some(rb - 1) { rest } else { format!("({rest})") };
            let pad = indent_of(clean, start);
            let arm = format!(" else {{\n{pad}    {v} = {k1};\n{pad}}}");
            out.push((cs(FAMILY), edit(source, &[(a, b, cs(&operand)), (bend + 1, bend + 1, cs(&arm))])));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "comma_assign_else_arm.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    #[test]
    fn comma_store_becomes_else_arm() {
        let src = cs("void f(u8 *arg0) {\n    M2C_UNK var_a1;\n\n    if ((arg0[0x1D] != 0) || (var_a1 = 0x6A, (D_8032AA80 == 0x1E))) {\n        var_a1 = 0x78;\n    }\n    g(var_a1);\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let t = s(&res[0].1);
        assert!(t.contains("|| (D_8032AA80 == 0x1E)) {\n        var_a1 = 0x78;\n    } else {\n        var_a1 = 0x6A;\n    }\n    g(var_a1);"), "{t}");
    }

    #[test]
    fn other_body_or_existing_else_is_left_alone() {
        let a = cs("void f(int x) {\n    int v;\n    if ((x != 0) || (v = 1, (x == 2))) {\n        h();\n    }\n}\n");
        assert!(variants(&a, &cs("f")).is_empty());
        let b = cs("void f(int x) {\n    int v;\n    if ((x != 0) || (v = 1, (x == 2))) {\n        v = 3;\n    } else {\n        v = 4;\n    }\n}\n");
        assert!(variants(&b, &cs("f")).is_empty());
    }
}
