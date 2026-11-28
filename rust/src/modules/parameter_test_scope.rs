//! parameter_test_scope.py: a parameter's early flag test computed in a one-shot scope (`do { flag = ...; } while (0);`)
//! so the parameter outranks its neighbours for a saved register. Only `variants` is public in Python.
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice, Edit};
use super::{cs, escape, rx};
use crate::pyre::DOTALL;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "parameter_test_scope";
const LIMIT: usize = 8;
const USES: usize = 3;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_parameters(part)`: the names in the parameter list (`void` and unnamed ones skipped).
fn parameters(part: &View) -> Vec<Text> {
    let head = slice(&part.clean, 0, part.opening);
    if !head.contains(&'(') || !head.contains(&')') {
        return vec![];
    }
    let open = head.iter().rposition(|&c| c == '(').unwrap();
    let shut = head.iter().rposition(|&c| c == ')').unwrap();
    let signature = slice(head, open + 1, shut);
    let tail = re(&format!(r"({IDENT})\s*(?:\[[^\]]*\])?\s*$"));
    let mut names = vec![];
    for piece in signature.split(|&c| c == ',') {
        if let Some(m) = tail.search(piece, 0) {
            let n = group(piece, &m, 1);
            if n != cs("void").as_slice() {
                names.push(n.to_vec());
            }
        }
    }
    names
}

/// `_flat(text)`: no `&&`, `||`, `?` or `,` at the top level.
fn flat(text: &[char]) -> bool {
    let mut depth = 0i64;
    for (index, &c) in text.iter().enumerate() {
        depth += "([".contains(c) as i64;
        depth -= ")]".contains(c) as i64;
        let pair = text.len() > index + 1 && ((c == '&' && text[index + 1] == '&') || (c == '|' && text[index + 1] == '|'));
        if depth == 0 && (pair || "?,".contains(c)) {
            return false;
        }
    }
    true
}

/// `_strip(text)`: `text` without one pair of parentheses that spans all of it.
fn strip_group(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && close(&text, 0, '(', ')') == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    text
}

fn fresh(clean: &[char], stem: &str) -> String {
    let (mut name, mut number) = (stem.to_string(), 0);
    while re(&format!(r"\b{}\b", esc(&cs(&name)))).search(clean, 0).is_some() {
        number += 1;
        name = format!("{stem}{number}");
    }
    name
}

/// `variants(source, name)`: the first flag test of each rarely used parameter computed in a one-shot scope (at most 8).
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body_at = part.opening + 1;
    let if_re = re(r"(?<![\w.])if\s*\(");
    let zero_re = rx(&[&cs(r"^(.*?)\s*(!=|==)\s*0\s*$")], DOTALL);
    let call_re = re(&format!(r"(?<![\w.>])(?!sizeof\b){IDENT}\s*\("));
    let mut out: Vec<Text> = vec![];
    for parameter in parameters(&part) {
        let word = re(&format!(r"(?<![\w.>]){}\b", esc(&parameter)));
        let uses = word.find_all(slice(clean, body_at, part.end)).len();
        if !(1..=USES).contains(&uses) {
            continue;
        }
        for hit in finditer(&if_re, clean, body_at, part.end) {
            let (hit_start, hit_end) = (hit[0].unwrap(), hit[1].unwrap());
            let before = rstrip(slice(clean, body_at, hit_start));
            if let Some(&last) = before.last() {
                if !";{}".contains(last) {
                    continue;
                }
            }
            let Some(end) = close(clean, hit_end - 1, '(', ')').filter(|&e| e != 0) else { continue };
            let condition = slice(source, hit_end, end - 1);
            if word.search(condition, 0).is_none() || !flat(slice(clean, hit_end, end - 1)) {
                continue;
            }
            let expression = strip_group(condition);
            let zero = zero_re.match_at(&expression, 0);
            let (lhs, op) = match &zero {
                Some(z) => (strip_group(group(&expression, z, 1)), Some(group(&expression, z, 2).to_vec())),
                None => (expression.clone(), None),
            };
            if lhs.is_empty() || word.search(&lhs, 0).is_none() {
                break;
            }
            if call_re.search(&lhs, 0).is_some() {
                continue;
            }
            let flag = fresh(clean, &format!("{}_flag", parameter.iter().collect::<String>()));
            let line = (rfind_char(clean, '\n', hit_start) + 1) as usize;
            let lead = slice(source, line, hit_start);
            let indent: Text = if lead.iter().all(|&c| py_isspace(c)) { lead.to_vec() } else { vec![] };
            let test: Text = match &op {
                Some(o) => cs(&format!("{flag} {} 0", o.iter().collect::<String>())),
                None => cs(&flag),
            };
            let mut scope = cs(&format!("do {{ {flag} = "));
            scope.extend_from_slice(&lhs);
            scope.extend(cs("; } while (0);\n"));
            scope.extend_from_slice(&indent);
            let declare = cs(&format!("\n    int {flag};"));
            let edits: Vec<Edit> = vec![(hit_start, hit_start, scope), (hit_end, end - 1, test), (part.opening + 1, part.opening + 1, declare)];
            out.push(edit(source, &edits));
            break;
        }
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    seen.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "parameter_test_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
