//! Rust-only repair: a temporary assigned once and passed straight to the next call, written inside the call.
//!
//! m2c names every sub-expression a call needs (`temp_ft3 = f(x) * p->w; g(a, temp_ft3, 0x7A);`). When the temporary is
//! used only as an argument of the very next statement, the game wrote the expression in the argument list; the
//! compiler then needs no variable for it and the multiply takes the destination register the target has.
//! Case: an N64 effect-start function (IDO 7.1 -O2): 40 -> 0 by inlining the product (call result and field read).
//!
//! The temporary must be declared in the function, mentioned exactly twice (the assignment and the use), the use must be
//! one top-level argument of the call that is the next statement, and the assignment's right side must hold no `?:`.
use super::aero_text::{match_close, skip_ws, split_top, text, trim_span};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_argument_temp_inline",
    families: &["call_argument_temp_inline"],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_argument_temp_inline";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    // `T temp;` declarations
    for d in finditer(&re(r"\b(?:f32|f64|s32|u32|s16|u16|s8|u8|int|float|double)\s+([A-Za-z_]\w*)\s*;[ \t]*\n?"), clean, part.opening, part.end) {
        let var = text(clean, d[2].unwrap(), d[3].unwrap());
        let mentions = finditer(&re(&format!(r"\b{var}\b")), clean, part.opening, part.end);
        if mentions.len() != 3 {
            continue;
        }
        let assign = &mentions[1];
        let (s0, _) = (assign[0].unwrap(), 0);
        let eq = skip_ws(clean, assign[1].unwrap());
        if clean.get(eq) != Some(&'=') || clean.get(eq + 1) == Some(&'=') {
            continue;
        }
        let Some(semi) = (eq..part.end).find(|&i| clean[i] == ';') else { continue };
        let (ra, rb) = trim_span(clean, eq + 1, semi);
        let rhs = text(clean, ra, rb);
        if rhs.contains('?') || rhs.is_empty() {
            continue;
        }
        // the next statement is a call whose argument is exactly the temporary
        let next = skip_ws(clean, semi + 1);
        let Some(open) = (next..part.end).find(|&i| clean[i] == '(') else { continue };
        let callee = text(clean, next, open);
        if !callee.trim().chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || callee.trim().is_empty() {
            continue;
        }
        let Some(close) = match_close(clean, open) else { continue };
        let use_at = mentions[2][0].unwrap();
        if use_at < open || use_at > close {
            continue;
        }
        let Some((ua, ub)) = split_top(clean, open + 1, close, ",").into_iter().map(|(a, b)| trim_span(clean, a, b)).find(|&(a, b)| text(clean, a, b) == var) else { continue };
        // the assignment is its own statement right before the call
        let stmt_start = s0;
        let between = text(clean, semi + 1, next);
        if !between.trim().is_empty() {
            continue;
        }
        let line_start = clean[..stmt_start].iter().rposition(|&c| c == '\n').map_or(stmt_start, |p| p + 1);
        if !clean[line_start..stmt_start].iter().all(|c| c.is_whitespace()) {
            continue;
        }
        let stmt_end = semi + 1 + clean[semi + 1..].iter().take_while(|&&c| c == '\n' || c == ' ').take(1).count();
        let _ = stmt_end;
        let edits = vec![
            (decl_from(clean, d[0].unwrap()), d[1].unwrap(), vec![]),
            (line_start, skip_ws_line(clean, semi + 1), vec![]),
            (ua, ub, cs(&rhs)),
        ];
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

/// The start of the line `at` is on, when only whitespace precedes `at` there; else `at`.
fn decl_from(t: &[char], at: usize) -> usize {
    let ls = t[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    if t[ls..at].iter().all(|c| c.is_whitespace()) { ls } else { at }
}

/// The index just past the newline that ends the line `at` is on (or `at` when there is none).
fn skip_ws_line(t: &[char], at: usize) -> usize {
    let mut i = at;
    while i < t.len() && t[i] != '\n' && t[i].is_whitespace() {
        i += 1;
    }
    if t.get(i) == Some(&'\n') { i + 1 } else { at }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_argument_temp_inline.variants" => {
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
    fn temporary_goes_into_the_call() {
        let src = cs("void f(f32 *p) {\n    f32 t;\n    s32 k;\n    t = p[1] * h(p[0]);\n    g(k, t, 0x7A);\n}\n");
        let r = variants(&src, &cs("f"));
        assert_eq!(r.len(), 1);
        let t: String = r[0].1.iter().collect();
        assert!(t.contains("void f(f32 *p) {\n    s32 k;\n    g(k, p[1] * h(p[0]), 0x7A);\n}"), "{t}");
    }

    #[test]
    fn a_second_use_keeps_the_temporary() {
        let src = cs("void f(f32 *p) {\n    f32 t;\n    t = p[1];\n    g(t);\n    g(t);\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
