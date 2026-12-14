//! Rust-only repair: drop redundant `!= 0` wrapper around a relational or equality comparison.
//!
//! m2c and earlier repair passes sometimes leave `if ((a < b) != 0)` instead of `if (a < b)`.
//! Under IDO (5.3 / 7.1), `if ((a < b) != 0)` materializes the comparison into a round-robin temp
//! register (`slt $tN, a, b; beqz $tN`) whereas `if (a < b)` emits the pseudo-branch
//! (`slt $at, a, b; beqz $at`), avoiding burning a temp register and shifting subsequent allocations.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "redundant_compare_zero_drop",
    families: &["redundant_compare_zero_drop"],
    needs: &["source", "name"],
    order: 86,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "redundant_compare_zero_drop";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn balanced_parens(s: &str) -> bool {
    let mut depth = 0i32;
    for ch in s.chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn has_top_level_compare(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    let mut found_cmp = false;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ if depth == 0 => {
                if i + 1 < bytes.len() {
                    let pair = &bytes[i..i + 2];
                    if pair == b"&&" || pair == b"||" {
                        return false;
                    }
                    if pair == b"<=" || pair == b">=" || pair == b"==" || pair == b"!=" {
                        found_cmp = true;
                        i += 2;
                        continue;
                    }
                    if pair == b"<<" || pair == b">>" {
                        i += 2;
                        continue;
                    }
                }
                if bytes[i] == b'<' || bytes[i] == b'>' {
                    found_cmp = true;
                } else if bytes[i] == b',' || bytes[i] == b'?' || bytes[i] == b':' {
                    return false;
                } else if bytes[i] == b'=' {
                    // Bare assignment at top level is not a comparison.
                    return false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    found_cmp && depth == 0
}

fn prev_non_ws(chars: &[char], idx: usize) -> Option<char> {
    let mut i = idx;
    while i > 0 {
        i -= 1;
        if !chars[i].is_whitespace() {
            return Some(chars[i]);
        }
    }
    None
}

fn next_non_ws(chars: &[char], idx: usize) -> Option<char> {
    let mut i = idx;
    while i < chars.len() {
        if !chars[i].is_whitespace() {
            return Some(chars[i]);
        }
        i += 1;
    }
    None
}

fn matching_open_paren(chars: &[char], close_idx: usize) -> Option<usize> {
    if chars.get(close_idx) != Some(&')') {
        return None;
    }
    let mut depth = 0i32;
    let mut i = close_idx + 1;
    while i > 0 {
        i -= 1;
        match chars[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            ';' | '{' | '}' => return None,
            _ => {}
        }
    }
    None
}

fn prev_non_ws_idx(chars: &[char], idx: usize) -> Option<usize> {
    let mut i = idx;
    while i > 0 {
        i -= 1;
        if !chars[i].is_whitespace() {
            return Some(i);
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    let pat = re(r"!=\s*0(?![0-9A-Za-z_xX])");
    let mut edits_all: Vec<(usize, usize, Vec<char>)> = vec![];

    for m in finditer(&pat, clean, part.opening, part.end) {
        let ne_start = m[0].unwrap();
        let end = m[1].unwrap();
        let Some(close_idx) = prev_non_ws_idx(clean, ne_start) else {
            continue;
        };
        if close_idx < part.opening || clean[close_idx] != ')' {
            continue;
        }
        let Some(start) = matching_open_paren(clean, close_idx) else {
            continue;
        };
        if start < part.opening {
            continue;
        }
        let inner = to_string(&clean[start + 1..close_idx]);
        let trimmed = inner.trim();
        if trimmed.is_empty() || !balanced_parens(trimmed) || !has_top_level_compare(trimmed) {
            continue;
        }
        let wrapped = prev_non_ws(clean, start) == Some('(') && next_non_ws(clean, end) == Some(')');
        let replacement = if wrapped {
            cs(trimmed)
        } else {
            cs(&format!("({trimmed})"))
        };
        push(edit(source, &[(start, end, replacement.clone())]));
        edits_all.push((start, end, replacement));
    }

    if edits_all.len() > 1 {
        push(edit(source, &edits_all));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "redundant_compare_zero_drop.variants" => {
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
    fn drops_redundant_ne_zero_in_if_condition() {
        let src = cs(
            "void f(int a, int b) {\n    if ((a < b) != 0) {\n        a = b;\n    }\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        assert!(to_string(&res[0].1).contains("if (a < b)"));
    }

    #[test]
    fn preserves_parens_inside_compound_condition() {
        let src = cs(
            "void f(int a, int b, int c) {\n    if (c && (a <= b) != 0) {\n        a = b;\n    }\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        assert!(to_string(&res[0].1).contains("if (c && (a <= b))"));
    }

    #[test]
    fn ignores_non_comparison_and_assignment() {
        let src = cs(
            "void f(int a, int b) {\n    if ((a & b) != 0) {\n        a = b;\n    }\n    if ((a = b) != 0) {\n        b = 0;\n    }\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }
}
