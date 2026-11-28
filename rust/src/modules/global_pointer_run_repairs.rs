//! global_pointer_run_repairs.py: a run of statements that re-reads a global pointer, using the local that already holds
//! it. Complete for every argument.
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, finditer, group, re, re_m};
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "global_pointer_run";
const IDENT: &str = r"[A-Za-z_]\w*";
const KEYWORDS: [&str; 8] = ["return", "else", "goto", "break", "continue", "case", "default", "do"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_statements(clean, a, b)`.
pub fn statements(clean: &[char], a: usize, b: usize) -> Vec<(usize, usize)> {
    let else_re = re(r"\s*else\b");
    let while_re = re(r"\s*while\b");
    let (mut result, mut pos) = (vec![], a);
    while pos < b {
        while pos < b && py_isspace(clean[pos]) {
            pos += 1;
        }
        if pos >= b {
            break;
        }
        let (start, mut depth) = (pos, 0i64);
        while pos < b {
            let ch = clean[pos];
            if ch == '(' {
                depth += 1;
            } else if ch == ')' {
                depth -= 1;
            } else if ch == ';' && depth == 0 {
                pos += 1;
                break;
            } else if ch == '{' && depth == 0 {
                pos = close(clean, pos, '{', '}').unwrap_or(b);
                let rest = &clean[pos.min(b)..b];
                if else_re.match_at(rest, 0).is_some() || (clean[start..(start + 2).min(clean.len())] == ['d', 'o'] && while_re.match_at(rest, 0).is_some()) {
                    continue;
                }
                break;
            }
            pos += 1;
        }
        result.push((start, pos));
    }
    result
}

pub fn blocks(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let mut v = vec![(opening + 1, end - 1)];
    let region = &clean[opening + 1..end - 1];
    for brace in re(r"\{").find_all(region) {
        let at = opening + 1 + brace[0].unwrap();
        if let Some(stop) = close(clean, at, '{', '}') {
            v.push((at + 1, stop - 1));
        }
    }
    v
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let body = &clean[opening..end];
    let mut pairs: Vec<(Text, Text)> = vec![];
    let copy_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*({IDENT})\s*;"));
    for c in finditer(&copy_re, body, 0, body.len()) {
        let (x, g) = (group(body, &c, 1).to_vec(), group(body, &c, 2).to_vec());
        let xs = st(&x);
        let declared = re_m(&format!(r"^[ \t]*[A-Za-z_][\w ]*\*[ \t]*{xs}[ \t]*;")).search(body, 0).is_some();
        let gdecl = re_m(&format!(r"^[ \t]*[\w ]+[ \t*]{}[ \t]*;", st(&g))).search(body, 0).is_some();
        if KEYWORDS.contains(&xs.as_str()) || KEYWORDS.contains(&st(&g).as_str()) || !declared || gdecl || pairs.contains(&(x.clone(), g.clone())) {
            continue;
        }
        pairs.push((x, g));
    }
    let call = re(&format!(r"(?<![\w.>])(?!(?:if|while|for|switch|return|sizeof)\b){IDENT}\s*\("));
    let jump = re(r"\b(?:return|goto|break|continue)\b");
    let mut result: Vec<(String, Text)> = vec![];
    for (x, g) in pairs {
        let (xs, gs) = (st(&x), st(&g));
        let word = re(&format!(r"(?<![\w.>]){gs}\b"));
        let copies = format!(r"(?<![\w.>]){xs}\s*=(?!=)\s*{gs}\s*;");
        let copies_re = re(&copies);
        let writes = re(&format!(r"(?<![\w.>])(?:{xs}|{gs})\s*(?:[-+*/&|^]|<<|>>)?=(?!=)"));
        let tail = re(&format!(r"(?<![\w.>]){xs}\s*=(?!=)\s*{gs}\s*;\s*$"));
        let is_copy = |t: &[char]| fullmatch(&[&cs(&copies)], 0, strip(t)).is_some() && { let _ = &copies_re; true };
        for (a, b) in blocks(&clean, opening, end) {
            let stmts = statements(&clean, a, b);
            let mut index = 0;
            while index < stmts.len() {
                let mut run: Vec<(usize, usize)> = vec![];
                while index < stmts.len() {
                    let text = &clean[stmts[index].0..stmts[index].1];
                    if call.search(text, 0).is_some() || jump.search(text, 0).is_some() {
                        break;
                    }
                    run.push(stmts[index]);
                    index += 1;
                }
                if run.is_empty() {
                    index += 1;
                    continue;
                }
                let mut already = false;
                while let Some(&(s, e)) = run.first() {
                    let t = &clean[s..e];
                    if word.search(t, 0).is_some() && !is_copy(t) {
                        break;
                    }
                    already = already || is_copy(t);
                    run.remove(0);
                }
                if run.is_empty() {
                    continue;
                }
                let reads: usize = run.iter().map(|&(s, e)| word.find_all(&clean[s..e]).len()).sum();
                let written: Text = run.iter().flat_map(|&(s, e)| clean[s..e].iter().copied()).collect();
                if reads < 3 || writes.search(&written, 0).is_some() {
                    continue;
                }
                let first = run[0].0;
                let last = run[run.len() - 1].1;
                let run_text = &source[first..last];
                already = already || tail.search(&clean[..first], 0).is_some();
                let mut text = source[..first].to_vec();
                if !already {
                    text.extend(cs(&format!("{xs} = {gs}; ")));
                }
                text.extend(sub(&word, run_text, &x));
                text.extend_from_slice(&source[last..]);
                let item = (FAMILY.to_string(), text);
                if !result.contains(&item) {
                    result.push(item);
                }
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_pointer_run_repairs.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
