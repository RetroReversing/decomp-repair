//! Rust-only repair: a shared ending written where the first `goto` to it stands, the later copy jumping back.
//!
//! GCC's cross-jumping keeps the copy of a shared tail that comes first in the function and turns the later ones into
//! jumps to it. m2c places a label at the copy the game's binary kept, so when the game's source had the code at the
//! first site and jumped to it from later ones, the draft has the reverse: an early `goto L;` and the code at a later
//! `L:`. Compiled, the early site jumps forward where the target jumps back, and every offset between them moves.
//! A 5,800-instruction N64 menu handler (SN GCC 2.8.1) had three such tails; moving one (`func_80013880()` then
//! `loadSaveBlockFromPak()` or a selection) to its first `goto` took the judge from 14685 to 13945.
//!
//! The code moved is everything from the label to the end of the block holding it, and it must end in `return;`, so
//! nothing falls out of it in either place; it may not hold `break`, `continue`, `case`, `default` or another label.
//! Children: the code moved to each earlier `goto` of the label, the first one first.
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "goto_target_to_first_site",
    families: &["goto_target_to_first_site"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "goto_target_to_first_site";
/// At most this many earlier `goto`s are offered per label.
const SITES: usize = 3;

fn text(slice: &[char]) -> String {
    slice.iter().collect()
}

/// The `}` closing the innermost block that holds `at`.
fn block_end(clean: &[char], at: usize, end: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in clean.iter().enumerate().take(end).skip(at) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
    }
    None
}

/// Whether the code ends in `return;` once closing braces and blanks are stripped.
fn ends_in_return(code: &[char]) -> bool {
    let mut t: Vec<char> = code.to_vec();
    loop {
        while t.last().is_some_and(|c| c.is_whitespace()) {
            t.pop();
        }
        if t.last() == Some(&'}') {
            t.pop();
            continue;
        }
        break;
    }
    let s = text(&t);
    s.ends_with("return;") && {
        let before = &s[..s.len() - "return;".len()];
        before.is_empty() || before.ends_with(|c: char| c.is_whitespace() || c == ';' || c == '{' || c == '}')
    }
}

/// Whether braces balance in the code (it is whole statements).
fn balanced(code: &[char]) -> bool {
    let mut depth = 0i64;
    for &c in code {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth < 0 {
                return false;
            }
        }
    }
    depth == 0
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = blank(&part.clean);
    let clean = &clean;
    let label_re = re(r"(?<![\w:?])([A-Za-z_]\w*)\s*:(?!:)");
    let forbidden = re(r"\b(?:break|continue|case|default)\b|(?<![\w:?])[A-Za-z_]\w*\s*:(?!:)");
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for m in finditer(&label_re, clean, part.opening + 1, part.end) {
        let label = text(group(clean, &m, 1));
        if label == "default" || label == "case" {
            continue;
        }
        let label_start = m[0].unwrap();
        let mut after_label = m[1].unwrap();
        if clean.get(after_label) == Some(&';') {
            after_label += 1; // `L:;`
        }
        // A label in a `?:` or after `case X` is not a statement label.
        let before: String = clean[part.opening + 1..label_start].iter().rev().skip_while(|c| c.is_whitespace()).take(1).collect();
        if !matches!(before.as_str(), ";" | "{" | "}" | "") {
            continue;
        }
        let Some(close_at) = block_end(clean, after_label, part.end) else { continue };
        let code = &part.source[after_label..close_at];
        let code_clean = &clean[after_label..close_at];
        if !ends_in_return(code_clean) || !balanced(code_clean) || forbidden.search(code_clean, 0).is_some() {
            continue;
        }
        let goto_re = re(&format!(r"\bgoto\s+{label}\s*;"));
        let gotos: Vec<(usize, usize)> = finditer(&goto_re, clean, part.opening + 1, label_start)
            .into_iter()
            .map(|g| (g[0].unwrap(), g[1].unwrap()))
            .collect();
        for &(g_start, g_end) in gotos.iter().take(SITES) {
            // The label stays outside any block the code would leave: the goto is not inside the label's own block.
            let mut body: Vec<char> = code.to_vec();
            while body.last().is_some_and(|c| c.is_whitespace()) {
                body.pop();
            }
            let close_line: Vec<char> = {
                let line_start = clean[..close_at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
                part.source[line_start..close_at].to_vec()
            };
            let goto_indent: String = {
                let line_start = clean[..g_start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
                part.source[line_start..g_start].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
            };
            let mut moved = cs(&format!("{{\n{label}:"));
            moved.extend(body);
            moved.extend(cs(&format!("\n{goto_indent}}}")));
            let mut back = cs(&format!("goto {label};\n"));
            back.extend(close_line.iter().copied().filter(|c| c.is_whitespace()));
            let edits: Vec<Edit> = vec![(g_start, g_end, moved), (label_start, close_at, back)];
            let candidate = edit(source, &edits);
            if candidate != source && seen.insert(candidate.clone()) {
                out.push((cs(FAMILY), candidate));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_target_to_first_site.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn moves_the_shared_tail_to_its_first_goto() {
        let source = "void f(void) {\n    if (a) {\n        x = 0;\n        goto L1;\n    }\n    if (b) {\n        y = 0;\nL1:\n        if (g() == 0) {\n            z = 1;\n            return;\n        }\n        h();\n        return;\n    }\n    w = 2;\n}\n";
        let out = texts(source);
        assert_eq!(out.len(), 1);
        let want = "void f(void) {\n    if (a) {\n        x = 0;\n        {\nL1:\n        if (g() == 0) {\n            z = 1;\n            return;\n        }\n        h();\n        return;\n        }\n    }\n    if (b) {\n        y = 0;\ngoto L1;\n    }\n    w = 2;\n}\n";
        assert_eq!(out[0], want);
    }

    #[test]
    fn leaves_tails_that_fall_through_or_break() {
        assert!(texts("void f(void) {\n    if (a) goto L1;\n    if (b) {\nL1:\n        h();\n    }\n    w = 2;\n}\n").is_empty());
        assert!(texts("void f(void) {\n    while (c) {\n        if (a) goto L1;\n        if (b) {\nL1:\n            if (d) break;\n            return;\n        }\n    }\n}\n").is_empty());
        // A goto after the label is a loop back, not a shared tail.
        assert!(texts("void f(void) {\n    if (b) {\nL1:\n        h();\n        return;\n    }\n    goto L1;\n}\n").is_empty());
    }

    #[test]
    fn ends_in_return_reads_braces() {
        assert!(ends_in_return(&cs("\n  { a = 1; return; }\n")));
        assert!(ends_in_return(&cs("return;")));
        assert!(!ends_in_return(&cs("noreturn;")));
        assert!(!ends_in_return(&cs("a = 1;")));
    }
}
