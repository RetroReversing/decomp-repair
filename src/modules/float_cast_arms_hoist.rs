//! Rust-only repair: the same integer cast of two float expressions in the arms of an if/else, cast once after it.
//!
//! m2c writes round-half-away as `if (x >= 0.0f) { v = (s32) (x + 0.5f); } else { v = (s32) (x - 0.5f); }`. The game
//! assigned each float expression to one float variable in its arm and cast once afterwards, so the two arms end in
//! the same `mov.s`/`cfc1` shape and share one `trunc.w.s`. Case: an N64 float-to-index helper (IDO 7.1 -O2) whose two
//! arms were register-only different (155 -> 0 with the temporary folded).
//!
//! Both arms must be exactly one assignment of the same variable through the same cast of an expression holding a
//! decimal point. The new `f32` local is declared at the top of the function.
use super::aero_text::{indent_of, match_close, skip_ws, text, trim_span};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_cast_arms_hoist",
    families: &["float_cast_arms_hoist"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_cast_arms_hoist";
const TEMP: &str = "cast_float_temp";
const CASTS: [&str; 7] = ["s32", "u32", "s16", "u16", "s8", "u8", "int"];

/// `V = (T) EXPR;` as (V, T, EXPR span) for the whole of `t[a..b]`.
fn arm(t: &[char], a: usize, b: usize) -> Option<(String, String, usize, usize)> {
    let (a, b) = trim_span(t, a, b);
    if b <= a || t[b - 1] != ';' {
        return None;
    }
    let eq = (a..b).find(|&i| t[i] == '=')?;
    let var = text(t, a, eq).trim().to_string();
    if var.is_empty() || !var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let mut p = skip_ws(t, eq + 1);
    if t.get(p) != Some(&'(') {
        return None;
    }
    let close = match_close(t, p)?;
    let ty = text(t, p + 1, close).trim().to_string();
    if !CASTS.contains(&ty.as_str()) {
        return None;
    }
    p = skip_ws(t, close + 1);
    let (ea, eb) = trim_span(t, p, b - 1);
    let expr = text(t, ea, eb);
    if !expr.contains('.') {
        return None;
    }
    Some((var, ty, ea, eb))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    for m in finditer(&re(r"\bif\s*\("), clean, part.opening, part.end) {
        let open = m[1].unwrap() - 1;
        let Some(close) = match_close(clean, open) else { continue };
        let b1 = skip_ws(clean, close + 1);
        if clean.get(b1) != Some(&'{') {
            continue;
        }
        let Some(e1) = match_close(clean, b1) else { continue };
        let kw = skip_ws(clean, e1 + 1);
        if text(clean, kw, (kw + 4).min(clean.len())) != "else" {
            continue;
        }
        let b2 = skip_ws(clean, kw + 4);
        if clean.get(b2) != Some(&'{') {
            continue;
        }
        let Some(e2) = match_close(clean, b2) else { continue };
        let (Some(x), Some(y)) = (arm(clean, b1 + 1, e1), arm(clean, b2 + 1, e2)) else { continue };
        if x.0 != y.0 || x.1 != y.1 {
            continue;
        }
        let pad = indent_of(clean, m[0].unwrap());
        // the arms assign the temporary: replace `V = (T) (` ... with `TEMP = ` (the expression stays)
        let arm_edit = |ar: &(String, String, usize, usize), from: usize| (from, ar.2, cs(&format!("{TEMP} = ")));
        let after = (e2 + 1, e2 + 1, cs(&format!("\n{pad}{} = ({}) {TEMP};", x.0, x.1)));
        let body_open = part.opening + 1;
        let decl = (body_open, body_open, cs(&format!("\n    f32 {TEMP};")));
        // the cast's own parentheses around the expression are dropped with it
        let strip = |ar: &(String, String, usize, usize)| {
            let (a, b) = (ar.2, ar.3);
            let keep = if clean[a] == '(' && match_close(clean, a) == Some(b - 1) { (a + 1, b - 1) } else { (a, b) };
            (keep.0, keep.1)
        };
        let mut edits = vec![decl, after];
        for (ar, (bstart, _)) in [(&x, (b1 + 1, e1)), (&y, (b2 + 1, e2))] {
            let (s, e) = strip(ar);
            let first = skip_ws(clean, bstart);
            edits.push((first, s, cs(&format!("{TEMP} = "))));
            let _ = arm_edit;
            if e < ar.3 {
                edits.push((e, ar.3, vec![]));
            }
        }
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_cast_arms_hoist.variants" => {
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

    #[test]
    fn arms_assign_a_float_and_cast_once() {
        let src = cs("s32 f(f32 x) {\n    s32 v;\n    if (x >= 0.0f) {\n        v = (s32) (x + 0.5f);\n    } else {\n        v = (s32) (x - 0.5f);\n    }\n    return v;\n}\n");
        let r = variants(&src, &cs("f"));
        assert_eq!(r.len(), 1);
        let t: String = r[0].1.iter().collect();
        assert!(t.contains("f32 cast_float_temp;") && t.contains("cast_float_temp = x + 0.5f;") && t.contains("cast_float_temp = x - 0.5f;"), "{t}");
        assert!(t.contains("    }\n    v = (s32) cast_float_temp;\n    return v;"), "{t}");
    }

    #[test]
    fn different_variables_are_left_alone() {
        let src = cs("void f(f32 x) {\n    s32 v, w;\n    if (x >= 0.0f) {\n        v = (s32) (x + 0.5f);\n    } else {\n        w = (s32) (x - 0.5f);\n    }\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
