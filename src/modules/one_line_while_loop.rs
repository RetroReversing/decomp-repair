//! Collapse single-statement multi-line `while (cond) {\n    stmt;\n}` loops
//! onto a single line `while (cond) stmt;`.
//!
//! Under `gcc-2.7.2-kmc -O2 -g`, a multi-line `while` body emits a `.loc`
//! debug line directive between a hoisted loop-header `mtc1`/load and the
//! loop body, causing the MIPS assembler to place the delay-slot `nop` AFTER
//! the loop label instead of before it (shifting the loop's backward branch
//! target by 4 bytes, e.g. `bc1t .Lfc` vs `bc1t .L100`, seen in `func_80138F60`).
//! Putting the single statement on the same line as `while (...)` removes the
//! `.loc` boundary and matches the exact branch target.

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "one_line_while_loop",
    families: &["one_line_while_loop"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let pat = re_m(r"^([ \t]*)while\s*\(([^\n{}]+)\)\s*\{\r?\n[ \t]*([^\n{};]+;)[ \t]*\r?\n[ \t]*\}");

    let mut matches: Vec<(usize, usize, Vec<char>)> = Vec::new();
    for m in finditer(&pat, source, 0, source.len()) {
        let Some(start) = m[0] else { continue };
        let Some(end) = m[1] else { continue };
        let indent: String = group(source, &m, 1).iter().collect();
        let cond_s: String = group(source, &m, 2).iter().collect();
        let stmt_s: String = group(source, &m, 3).iter().collect();
        let cond = cond_s.trim();
        let stmt = stmt_s.trim();
        if cond.is_empty() || stmt.is_empty() {
            continue;
        }
        let replacement: Vec<char> = format!("{indent}while ({cond}) {stmt}").chars().collect();
        matches.push((start, end, replacement));
    }

    if matches.is_empty() {
        return Vec::new();
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for (start, end, replacement) in &matches {
        let mut candidate = Vec::with_capacity(source.len());
        candidate.extend_from_slice(&source[..*start]);
        candidate.extend_from_slice(replacement);
        candidate.extend_from_slice(&source[*end..]);
        if candidate != source {
            out.push((cs("one_line_while_loop"), candidate));
        }
    }

    if matches.len() > 1 {
        let mut candidate = Vec::with_capacity(source.len());
        let mut cursor = 0usize;
        for (start, end, replacement) in &matches {
            candidate.extend_from_slice(&source[cursor..*start]);
            candidate.extend_from_slice(replacement);
            cursor = *end;
        }
        candidate.extend_from_slice(&source[cursor..]);
        if candidate != source && !out.iter().any(|(_, c)| c == &candidate) {
            out.push((cs("one_line_while_loop"), candidate));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "one_line_while_loop.variants" => {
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
    fn collapses_single_stmt_while_loops() {
        let src: Vec<char> = "\
void func_80138F60(void) {
    while (D_80121420.v >= 6.283185f) {
        D_80121420.v -= 6.283185f;
    }
    while (D_80121420.v < 0.0f) {
        D_80121420.v += 6.283185f;
    }
}
"
        .chars()
        .collect();
        let out = variants(&src, &cs("func_80138F60"));
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].0, cs("one_line_while_loop"));
        let combined: String = out[2].1.iter().collect();
        assert!(combined.contains("    while (D_80121420.v >= 6.283185f) D_80121420.v -= 6.283185f;"));
        assert!(combined.contains("    while (D_80121420.v < 0.0f) D_80121420.v += 6.283185f;"));
    }
}
