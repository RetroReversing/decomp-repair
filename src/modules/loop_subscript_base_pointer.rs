//! loop_subscript_base_pointer.py: a loop's `(p + (e))[i]` store or read, with `p + (e)` invariant in the loop, written
//! through a pointer set before it. Complete (the `_scan` kernels are the pure-Python loops).
//! `variants` answers `Err(Ni)` where Python would raise (an unclosed enclosing block).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
pub struct Ni;

const FAMILY: &str = "loop_subscript_base_pointer";
const LIMIT: usize = 24;
const INNER: &str = r"\((?:[^()]|\([^()]*\))*\)";
const KEYWORDS: [&str; 12] = ["return", "goto", "break", "continue", "if", "else", "do", "while", "for", "switch", "case", "default"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn is_keyword(t: &[char]) -> bool {
    KEYWORDS.iter().any(|k| cs(k) == t)
}

/// `_python_close(clean, at, left, right)`: the index of the closing bracket.
fn close_at(clean: &[char], at: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for i in at..clean.len() {
        depth += (clean[i] == left) as i64 - (clean[i] == right) as i64;
        if depth == 0 {
            return Some(i);
        }
    }
    None
}

fn open_of(clean: &[char], at: usize, lo: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = at;
    while i > lo {
        i -= 1;
        if clean[i] == '}' {
            depth += 1;
        } else if clean[i] == '{' {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
    }
    // Python's range(at - 1, lo - 1, -1) includes `lo` itself
    None
}

fn loops(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize, usize)> {
    let mut out = vec![];
    let pat = re(r"\b(?:for|while)\s*\(|\bdo\s*\{");
    let brace = re(r"\s*\{");
    let tail_re = re(r"\s*while\s*\(");
    for lp in finditer(&pat, clean, lo, hi) {
        let (ls, le) = (lp[0].unwrap(), lp[1].unwrap());
        let mut at = le - 1;
        if clean[at] == '(' {
            let shut = close_at(clean, at, '(', ')');
            let b = shut.and_then(|s| brace.match_at(clean, s + 1));
            let Some(b) = b else { continue };
            at = b[1].unwrap() - 1;
        }
        let Some(mut end) = close_at(clean, at, '{', '}') else { continue };
        if slice(clean, ls, ls + 2) == &cs("do")[..] {
            let tail = tail_re.match_at(clean, end + 1);
            let shut = tail.and_then(|t| close_at(clean, t[1].unwrap() - 1, '(', ')'));
            let Some(shut) = shut else { continue };
            end = shut + 1;
        }
        out.push((ls, at, end));
    }
    out
}

fn writes(text: &[char], var: &[char]) -> bool {
    let v = esc(var);
    re(&format!(r"\b{v}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{v}\b|\b{v}\s*(?:\+\+|--)")).search(text, 0).is_some()
}

fn statements(clean: &[char], opening: usize, closing: usize) -> (Vec<usize>, usize) {
    let (mut ends, mut depth, mut i) = (vec![], 0i64, opening + 1);
    let tail_re = re(r"\s*(?:while\b|else\b)");
    while i < closing {
        let ch = clean[i];
        if "({[".contains(ch) {
            depth += 1;
        } else if ")}]".contains(ch) {
            depth -= 1;
            if ch == '}' && depth == 0 && tail_re.match_at(slice(clean, i + 1, closing), 0).is_none() {
                ends.push(i + 1);
            }
        } else if ch == ';' && depth == 0 {
            ends.push(i + 1);
        }
        i += 1;
    }
    let decl = re(r"\s*(?:(?:unsigned|signed|const|struct|union)\s+)*[A-Za-z_]\w*(?:\s*\*+\s*|\s+)[A-Za-z_]\w*(?:\s*\[[^\]]*\])?\s*(?:=[^;]*)?;");
    let word = re(r"\s*(\w+)");
    let assign = re(r"\s*\w+\s*=");
    let mut at = opening + 1;
    loop {
        let Some(d) = decl.match_at(clean, at) else { break };
        let rest = &clean[at..];
        let w = word.match_at(rest, 0).unwrap();
        if is_keyword(group(rest, &w, 1)) {
            break;
        }
        if assign.match_at(rest, 0).is_some() {
            break;
        }
        at = d[1].unwrap();
    }
    (ends, at)
}

fn pointer_type(texts: &[&[char]], var: &[char]) -> Option<Text> {
    let pat = re(&format!(r"((?:(?:unsigned|signed|const)\s+)*[A-Za-z_]\w*)\s*\*\s*{}\s*[;,=)]", esc(var)));
    for text in texts {
        if let Some(hit) = pat.search(text, 0) {
            let g = group(text, &hit, 1);
            if !is_keyword(g) {
                return Some(g.to_vec());
            }
        }
    }
    None
}

fn fresh(clean: &[char]) -> Text {
    let (mut name, mut n) = (cs("sb"), 0);
    while re(&format!(r"\b{}\b", esc(&name))).search(clean, 0).is_some() {
        n += 1;
        name = cs(&format!("sb{n}"));
    }
    name
}

pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, Ni> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let (clean, lo, hi) = (&part.clean, part.opening, part.end);
    let params: Text = match clean[..lo].iter().rposition(|&c| c == '(') {
        Some(i) => clean[i..lo].to_vec(),
        None => vec![],
    };
    let lps = loops(clean, lo, hi);
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<(usize, Text)> = vec![];
    let sub_re = re(&format!(r"\(\s*({IDENT})\s*\+\s*({INNER}|{IDENT})\s*\)\s*\["));
    for hit in finditer(&sub_re, clean, lo, hi) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let (ptr, expr) = (group(clean, &hit, 1).to_vec(), group(clean, &hit, 2).to_vec());
        let mut best: Option<(usize, usize, usize)> = None;
        for l in lps.iter().filter(|l| l.1 < hs && hs < l.2) {
            if best.is_none_or(|b| l.1 > b.1) {
                best = Some(*l);
            }
        }
        let Some((start, _body, end)) = best else { continue };
        let text = slice(source, hs, he);
        let key: Text = text.iter().copied().filter(|&c| !py_isspace(c)).collect();
        if seen.iter().any(|(s, k)| *s == start && *k == key) {
            continue;
        }
        seen.push((start, key));
        let mut names: BTreeSet<Text> = BTreeSet::new();
        names.insert(ptr.clone());
        for m in re(IDENT).find_all(&expr) {
            names.insert(expr[m[0].unwrap()..m[1].unwrap()].to_vec());
        }
        let region = slice(clean, start, end);
        if names.iter().any(|n| writes(region, n)) {
            continue;
        }
        let Some(ptype) = pointer_type(&[slice(clean, lo, hi), &params], &ptr) else { continue };
        let Some(opening) = open_of(clean, start, lo) else { continue };
        let closing = close_at(clean, opening, '{', '}').ok_or(Ni)?;
        let (ends, decl_end) = statements(clean, opening, closing);
        let before: Vec<usize> = ends.iter().copied().filter(|&e| decl_end < e && e <= start).collect();
        let (mut first, mut prev) = (decl_end, decl_end);
        for &e in &before {
            if names.iter().any(|n| writes(slice(clean, prev, e), n)) {
                first = e;
            }
            prev = e;
        }
        let mut points = vec![first];
        points.extend(before.iter().copied().filter(|&e| e > first));
        let line = clean[..start.min(clean.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let tail = &source[line.min(source.len())..];
        let indent: Text = tail.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let var = fresh(clean);
        let sub = re(&format!(r"\(\s*{}\s*\+\s*{}\s*\)\s*\[", esc(&ptr), esc(&expr)));
        let loop_text = slice(source, start, end);
        let mut renamed = vec![];
        let mut last = 0;
        for m in sub.find_all(loop_text) {
            renamed.extend_from_slice(&loop_text[last..m[0].unwrap()]);
            renamed.extend_from_slice(&var);
            renamed.push('[');
            last = m[1].unwrap();
        }
        renamed.extend_from_slice(&loop_text[last..]);
        let mk = |s: &str| -> Text { let mut t = cs("\n"); t.extend(&indent); t.extend(cs(s)); t };
        let v: String = var.iter().collect();
        let (p, e): (String, String) = (ptr.iter().collect(), expr.iter().collect());
        let pt: String = ptype.iter().collect();
        let decl = mk(&format!("{pt} *{v};"));
        for point in points {
            let setter = mk(&format!("{v} = {p} + {e};"));
            let edits: Vec<Edit> = if point == decl_end {
                let mut both = decl.clone();
                both.extend(&setter);
                vec![(decl_end, decl_end, both), (start, end, renamed.clone())]
            } else {
                vec![(decl_end, decl_end, decl.clone()), (point, point, setter), (start, end, renamed.clone())]
            };
            out.push((FAMILY.to_string(), edit(source, &edits)));
            if out.len() >= LIMIT {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_subscript_base_pointer.variants" => match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            Err(Ni) => Some("ni".to_string()),
        },
        _ => None,
    }
}
