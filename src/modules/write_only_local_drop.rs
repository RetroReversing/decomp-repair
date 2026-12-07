//! write_only_local_drop: a local the function only ever assigns (never reads), its declaration and every plain
//! `name = expr;` taken out. A search's scaffolding often leaves such a write-only local behind (`dlp = &gfxCursor;`
//! re-stated after each command of a display-list builder); the statements are dead, but they still steer GCC 2.7.2's
//! allocation (the address build gets its own pseudo whose preference spreads to the cursor's register), so a source
//! that keeps them allocates the cursor in another register than the target. Removed, the 552-instruction sprite
//! builder this was found on went from 150 to 70 under SN GCC 2.7.2 `-O1` (docs/learnings in decompdecomp).
//! Only a local whose every assignment is pure (no call, no `++`/`--`, no nested assignment) is dropped, so the
//! program's behaviour is unchanged.

use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "write_only_local_drop",
    families: &["write_only_local_drop"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "write_only_local_drop";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The function's body (between its outermost braces) as a char range, or `None`.
fn body(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let n = st(name);
    let head = re(&format!(r"\b{}\s*\([^;{{}}]*\)\s*\{{", regex_escape(&n)));
    let m = finditer(&head, source, 0, source.len()).into_iter().next()?;
    let open = m[1].unwrap() - 1;
    let mut depth = 0i32;
    for (i, &c) in source.iter().enumerate().skip(open) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some((open + 1, i));
            }
        }
    }
    None
}

fn regex_escape(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() || c == '_' { c.to_string() } else { format!("\\{c}") }).collect()
}

/// A right-hand side with no side effect: no call, no increment, no nested assignment.
fn pure(expr: &str) -> bool {
    if expr.contains("++") || expr.contains("--") {
        return false;
    }
    let cleaned = expr.replace("==", "").replace("!=", "").replace("<=", "").replace(">=", "");
    if cleaned.contains('=') {
        return false;
    }
    // A call: a name or `)` followed by `(` that does not open a cast (casts are `(type)` before an operand).
    let call = re(r"[A-Za-z_]\w*\s*\(");
    let chars = cs(&cleaned);
    for m in finditer(&call, &chars, 0, chars.len()) {
        let word: String = st(&chars[m[0].unwrap()..m[1].unwrap()]).trim_end_matches('(').trim().to_string();
        if !matches!(word.as_str(), "sizeof") {
            return false;
        }
    }
    true
}

/// Line spans (start, end-including-newline) of the lines to remove for local `local`, or `None` when it is read.
fn removable(source: &[char], lo: usize, hi: usize, local: &str) -> Option<Vec<(usize, usize)>> {
    let word = re(&format!(r"\b{}\b", regex_escape(local)));
    let mut lines: Vec<(usize, usize)> = vec![];
    for m in finditer(&word, source, lo, hi) {
        let at = m[0].unwrap();
        let ls = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let le = source[at..].iter().position(|&c| c == '\n').map_or(source.len(), |p| at + p + 1);
        let line = st(&source[ls..le]);
        let t = line.trim();
        let decl = re(&format!(r"^(?:[A-Za-z_]\w*\s+)+\**\s*{}\s*;$", regex_escape(local)));
        let assign = re(&format!(r"^{}\s*=\s*([^;]*);$", regex_escape(local)));
        let tc = cs(t);
        if !finditer(&decl, &tc, 0, tc.len()).is_empty() {
            // `void **dlp;` but not a statement such as `return dlp;`.
            if t.starts_with("return") {
                return None;
            }
        } else if let Some(a) = finditer(&assign, &tc, 0, tc.len()).into_iter().next() {
            if !pure(&st(group(&tc, &a, 1))) {
                return None;
            }
        } else {
            return None;
        }
        if lines.last() != Some(&(ls, le)) {
            lines.push((ls, le));
        }
    }
    if lines.len() < 2 {
        return None;
    }
    Some(lines)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((lo, hi)) = body(source, name) else { return vec![] };
    // Candidate locals: names declared on their own line at block scope, `TYPE [*]name;`.
    let decl = re_m(r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+\**[ \t]*([A-Za-z_]\w*)[ \t]*;[ \t]*$");
    let mut found: Vec<(String, Vec<(usize, usize)>)> = vec![];
    for m in finditer(&decl, source, lo, hi) {
        let local = st(group(source, &m, 1));
        let (s, _) = span(&m, 0);
        let line = st(&source[s..m[1].unwrap()]);
        if line.trim_start().starts_with("return") || found.iter().any(|(n, _)| *n == local) {
            continue;
        }
        if let Some(lines) = removable(source, lo, hi, &local) {
            found.push((local, lines));
        }
    }
    let apply = |sets: &[&Vec<(usize, usize)>]| -> Vec<char> {
        let mut all: Vec<(usize, usize)> = sets.iter().flat_map(|v| v.iter().copied()).collect();
        all.sort();
        all.dedup();
        let mut out = source.to_vec();
        for (a, b) in all.into_iter().rev() {
            out.drain(a..b);
        }
        out
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    if found.len() > 1 {
        out.push((cs(FAMILY), apply(&found.iter().map(|(_, l)| l).collect::<Vec<_>>())));
    }
    for (_, lines) in &found {
        out.push((cs(FAMILY), apply(&[lines])));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "write_only_local_drop.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_a_local_that_is_only_assigned() {
        let src = cs("extern void *gfxCursor;\nvoid f(s32 a) {\n    void **dlp;\n    s32 x;\n    dlp = &gfxCursor;\n    x = a + 1;\n    g(x);\n    dlp = &gfxCursor;\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let t: String = res[0].1.iter().collect();
        assert!(!t.contains("dlp"));
        assert!(t.contains("x = a + 1;"));
    }

    #[test]
    fn keeps_a_local_that_is_read_or_assigned_from_a_call() {
        let read = cs("void f(void) {\n    s32 x;\n    x = 1;\n    g(x);\n}\n");
        assert!(variants(&read, &cs("f")).is_empty());
        let call = cs("void f(void) {\n    s32 x;\n    x = g();\n    x = 2;\n}\n");
        assert!(variants(&call, &cs("f")).is_empty());
    }
}
