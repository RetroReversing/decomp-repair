//! arm_pointer_parameter_copy.py: a pointer parameter copied into a local inside each arm of the `if` that tests it, the
//! arms' loads through the copy. `variants(source, name)` returns `[(family, new_source)]`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, lstrip, re, slice, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "arm_pointer_parameter_copy";
const LIMIT: usize = 6;
const KEYWORDS: [&str; 13] = ["return", "goto", "break", "continue", "if", "else", "while", "do", "for", "switch", "case", "default", "sizeof"];
const TYPES: &str = r"(?:const|volatile|unsigned|signed|struct|union|enum|static|register|extern)\b";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// `_parameters(part)`: `[(name, type)]` of the definition's pointer parameters.
fn parameters(clean: &[char], source: &[char], opening: usize) -> Vec<(Text, Text)> {
    let head = slice(clean, 0, opening);
    let (Some(l), Some(r)) = (head.iter().rposition(|&c| c == '('), head.iter().rposition(|&c| c == ')')) else { return vec![] };
    let signature = slice(source, l + 1, r);
    let piece_re = re(&format!(r"(?:\s*([\w\s]+?\s*\*[\s*]*)({IDENT})\s*)\Z"));
    let ws = re(r"\s+");
    let mut out = vec![];
    for piece in signature.split(|&c| c == ',') {
        if let Some(f) = piece_re.match_at(piece, 0) {
            let ty = group(piece, &f, 1);
            let mut norm: Text = vec![];
            let mut at = 0;
            for m in ws.find_all(ty) {
                norm.extend_from_slice(&ty[at..m[0].unwrap()]);
                norm.push(' ');
                at = m[1].unwrap();
            }
            norm.extend_from_slice(&ty[at..]);
            out.push((group(piece, &f, 2).to_vec(), strip(&norm).to_vec()));
        }
    }
    out
}

/// `_uses(text, parameter, start, end)`: offsets (relative to the slice) of each read of `parameter`.
fn uses(text: &[char], parameter: &[char], start: usize, end: Option<usize>) -> Vec<usize> {
    let seg = slice(text, start, end.unwrap_or(text.len()));
    re(&format!(r"(?<![\w.>]){}\b", esc(parameter))).find_all(seg).iter().map(|m| m[0].unwrap()).collect()
}

fn written(body: &[char], parameter: &[char]) -> bool {
    let n = esc(parameter);
    re(&format!(r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(body, 0).is_some()
        || re(&format!(r"(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)")).search(body, 0).is_some()
        || re(&format!(r"(?&)\s*{n}\b(?!\s*[-.\[])")).search(body, 0).is_some()
}

fn declares(text: &[char]) -> bool {
    let first = lstrip(text);
    if re(TYPES).match_at(first, 0).is_some() {
        return true;
    }
    match re(&format!(r"({IDENT})[\s*]+({IDENT})\s*[;=\[,]")).match_at(first, 0) {
        Some(w) => !KEYWORDS.contains(&st(group(first, &w, 1)).as_str()),
        None => false,
    }
}

fn fresh(clean: &[char], stem: &str) -> String {
    let (mut name, mut number) = (stem.to_string(), 0);
    while re(&format!(r"\b{}\b", name)).search(clean, 0).is_some() {
        number += 1;
        name = format!("{stem}{number}");
    }
    name
}

fn enclosing_end(clean: &[char], position: usize, opening: usize, end: usize) -> usize {
    let (mut depth, mut at) = (0, position);
    while at > opening {
        at -= 1;
        if clean[at] == '}' {
            depth += 1;
        } else if clean[at] == '{' {
            if depth == 0 {
                break;
            }
            depth -= 1;
        }
    }
    let closing = if at > opening { close(clean, at, '{', '}') } else { Some(end) };
    closing.unwrap_or(end).wrapping_sub(1)
}

fn replace(clean: &[char], parameter: &[char], copy: &str, start: usize, end: usize) -> Vec<Edit> {
    uses(clean, parameter, start, Some(end)).iter().map(|&at| (start + at, start + at + parameter.len(), cs(copy))).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body_at = part.opening + 1;
    let body = slice(clean, body_at, part.end);
    let mut out: Vec<Text> = vec![];
    let (if_re, else_re) = (re(r"(?<![\w.])if\s*\("), re(r"\s*else\s*\{"));
    for (parameter, kind) in parameters(clean, source, part.opening) {
        if uses(body, &parameter, 0, None).is_empty() || written(body, &parameter) {
            continue;
        }
        for hit in finditer(&if_re, clean, body_at, part.end) {
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            if re(r"\belse\s*$").search(slice(clean, body_at, hs), 0).is_some() {
                continue;
            }
            let Some(condition_end) = close(clean, he - 1, '(', ')') else { continue };
            if uses(clean, &parameter, he, Some(condition_end - 1)).is_empty() {
                continue;
            }
            let Some(then_open) = re(r"\s*\{").match_at(slice(clean, condition_end, clean.len()), 0) else { continue };
            let then_at = condition_end + then_open[1].unwrap() - 1;
            let Some(then_end) = close(clean, then_at, '{', '}') else { continue };
            let Some(other) = else_re.match_at(clean, then_end) else { continue };
            let else_at = other[1].unwrap() - 1;
            let Some(else_end) = close(clean, else_at, '{', '}') else { continue };
            let arms = [(then_at, then_end), (else_at, else_end)];
            if arms.iter().any(|&(a, b)| uses(clean, &parameter, a + 1, Some(b - 1)).is_empty() || declares(slice(clean, a + 1, b - 1))) {
                continue;
            }
            let copy = fresh(clean, "p");
            let stars = kind.iter().filter(|&&c| c == '*').count();
            let bare: Text = kind.iter().copied().filter(|&c| c != '*').collect();
            let declare: Edit = (body_at, body_at, cs(&format!("\n    {} {}{copy};", st(strip(&bare)), "*".repeat(stars))));
            let mut changes = vec![declare];
            for &(a, b) in &arms {
                changes.push((a + 1, a + 1, cs(&format!("\n        {copy} = {};", st(&parameter)))));
                changes.extend(replace(clean, &parameter, &copy, a + 1, b - 1));
            }
            let mut block_end = enclosing_end(clean, hs, part.opening, part.end);
            // past a `case`, `default` or label the code is reached without the arms that set the copy
            if let Some(label) = re(&format!(r"\b(?:case|default)\b|(?<=[;{{}}])\s*{IDENT}\s*:(?!:)")).search(slice(clean, else_end, block_end), 0) {
                block_end = else_end + label[0].unwrap();
            }
            let after = replace(clean, &parameter, &copy, else_end, block_end);
            if !after.is_empty() {
                let mut all = changes.clone();
                all.extend(after);
                out.push(edit(source, &all));
            }
            out.push(edit(source, &changes));
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for t in out {
        if !uniq.contains(&t) {
            uniq.push(t);
        }
    }
    uniq.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_pointer_parameter_copy.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f.chars().collect::<Vec<_>>().as_slice()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_is_not_read_past_a_label() {
        let source = "void f(s32 *p, s32 k) {\n    switch (k) {\n    case 0:\n        if (p[0] != 0) {\n            g(p);\n        } else {\n            h(p);\n        }\n        break;\n    default:\n        p[1] = 0;\n        break;\n    }\n}\n";
        for (_, child) in variants(&cs(source), &cs("f")) {
            assert!(st(&child).contains("p[1] = 0;"));
        }
    }
}
