//! float_difference_locals.py: the integer differences a float expression converts, each named in a float local before
//! the statement. `variants` answers `None` ("keep the Python") only when a number in a minuend does not fit 128 bits.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{find_ch, rfind_ch, strip};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "float_difference_locals";
const FRESH: &str = "repair_diff";
const SITES: usize = 4;
const DIFFERENCES: usize = 8;
const NOT_CALLS: [&str; 4] = ["if", "return", "sizeof", "M2C_FIELD"];

fn words(t: &[char]) -> Vec<Text> {
    t.split(|&c| py_isspace(c)).filter(|p| !p.is_empty()).map(|p| p.to_vec()).collect()
}
fn squash(t: &[char]) -> Text {
    words(t).join(&' ')
}

/// `_minus`: where the last binary `-` outside every bracket is.
fn minus(text: &[char]) -> Option<usize> {
    let (mut depth, mut found) = (0isize, None);
    let tail = re(r"[\w)\]]\s*$");
    for (at, &c) in text.iter().enumerate() {
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if c == '-' && depth == 0 {
            let next = text.get(at + 1).copied();
            let prev = if at == 0 { None } else { Some(text[at - 1]) };
            if !matches!(next, Some('>') | Some('-') | Some('=')) && prev != Some('-') && tail.search(&text[..at], 0).is_some() {
                found = Some(at);
            }
        }
    }
    found
}

fn pure(text: &[char]) -> bool {
    if re(r"\+\+|--|&&|\|\||\?|<<=|>>=").search(text, 0).is_some() {
        return false;
    }
    let call = re(&format!(r"(?<![\w.])({IDENT})\s*\("));
    call.find_all(text).iter().all(|m| {
        let n: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
        NOT_CALLS.contains(&n.as_str()) || n == "M2C_BITWISE"
    })
}

fn statements(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let starts = re(r"(?<=[;{}])\s*");
    let if_head = re(r"if\s*\(");
    let skip1 = re(r"(?:else|for|while|do|switch|case|default|goto|f32|float|struct|union|typedef|extern|static)\b|[{}]");
    let skip2 = re(&format!(r"(?!return\b){IDENT}[\s*]+{IDENT}\s*[=;,\[]"));
    for hit in finditer(&starts, clean, lo, hi) {
        let start = hit[1].unwrap();
        let rest = slice(clean, start, hi);
        let end: Option<usize>;
        if if_head.match_at(rest, 0).is_some() {
            let open = find_ch(clean, '(', start, clean.len()).unwrap();
            end = close(clean, open, '(', ')');
        } else if skip1.match_at(rest, 0).is_some() || skip2.match_at(rest, 0).is_some() {
            continue;
        } else {
            let e = find_ch(clean, ';', start, hi);
            // Python `clean[start:end]` with end == -1 reads up to the last character
            let upto = e.unwrap_or(clean.len().saturating_sub(1));
            if slice(clean, start, upto).contains(&'{') {
                continue;
            }
            end = e.map(|x| x + 1);
        }
        if let Some(e) = end {
            out.push((start, e));
        }
    }
    out
}

/// (start, stop, minuend, subtrahend) of each float conversion of a difference.
fn differences(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize, Text, Text)> {
    let cast = re(r"\(\s*(?:f32|float)\s*\)\s*(?=\()");
    let mut out = vec![];
    for hit in finditer(&cast, clean, start, end) {
        let Some(shut) = close(clean, hit[1].unwrap(), '(', ')') else { continue };
        if shut > end {
            continue;
        }
        let inner = slice(clean, hit[1].unwrap() + 1, shut - 1);
        let Some(at) = minus(inner) else { continue };
        out.push((hit[0].unwrap(), shut, squash(&inner[..at]), squash(&inner[at + 1..])));
    }
    out
}

fn numbers(text: &[char]) -> Result<Vec<u128>, ()> {
    let mut out = vec![];
    for m in re(r"(?<![\w])(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*(?![\w.])").find_all(text) {
        let w = &text[m[0].unwrap()..m[1].unwrap()];
        let w: Text = w[..w.iter().rposition(|c| !"uUlL".contains(*c)).map_or(0, |p| p + 1)].to_vec();
        let s: String = w.iter().collect();
        let v = if s.starts_with("0x") || s.starts_with("0X") {
            u128::from_str_radix(&s[2..], 16)
        } else {
            s.parse::<u128>()
        };
        out.push(v.map_err(|_| ())?);
    }
    Ok(out)
}

fn orders(pairs: &[(Text, Text)]) -> Result<Vec<Vec<usize>>, ()> {
    let written: Vec<usize> = (0..pairs.len()).collect();
    let mut first: Vec<(Text, usize)> = vec![];
    for (i, (_, sub)) in pairs.iter().enumerate() {
        if !first.iter().any(|(s, _)| s == sub) {
            first.push((sub.clone(), i));
        }
    }
    let f = |i: usize| first.iter().find(|(s, _)| *s == pairs[i].1).unwrap().1;
    let nums: Vec<Vec<u128>> = pairs.iter().map(|p| numbers(&p.0)).collect::<Result<_, _>>()?;
    let mut grouped = written.clone();
    grouped.sort_by_key(|&i| f(i));
    let mut numbered = written.clone();
    numbered.sort_by_key(|&i| (f(i), nums[i].clone()));
    let mut alone = written.clone();
    alone.sort_by_key(|&i| nums[i].clone());
    let mut out: Vec<Vec<usize>> = vec![];
    for o in [numbered, grouped, written, alone] {
        if !out.contains(&o) {
            out.push(o);
        }
    }
    Ok(out)
}

/// `variants(source, name)`; `None`: Python reads a number this port cannot hold.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let _ = (escape, re_m);
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if super::pattern_repairs::contains(source, FRESH) || re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let (mut out, mut sites) = (vec![], 0usize);
    let assign = re(r"(?<![=!<>])=(?!=)");
    let cast = re(r"\(\s*(?:f32|float)\s*\)\s*(?=\()");
    let cast_type = re(r"\(\s*(f32|float)\s*\)\s*(?=\()");
    for (start, end) in statements(clean, part.opening, part.end - 1) {
        let found = differences(clean, start, end);
        let text = slice(clean, start, end);
        let limit = if text.starts_with(&cs("if")) { 0 } else { 1 };
        if found.len() < 2 || sites == SITES || !pure(text) || assign.find_all(text).len() > limit {
            continue;
        }
        let mut pairs: Vec<(Text, Text)> = vec![];
        for (_, _, a, b) in &found {
            if !pairs.iter().any(|p| p.0 == *a && p.1 == *b) {
                pairs.push((a.clone(), b.clone()));
            }
        }
        if !(2 <= pairs.len() && pairs.len() <= DIFFERENCES) {
            continue;
        }
        sites += 1;
        let line = rfind_ch(clean, '\n', 0, start).map_or(0, |p| p + 1);
        let indent = if strip(slice(clean, line, start)).is_empty() { slice(clean, line, start).to_vec() } else { cs("    ") };
        let t = cast_type.match_at(clean, found[0].0).unwrap();
        let kind = clean[t[2].unwrap()..t[3].unwrap()].to_vec();
        for order in orders(&pairs).ok()? {
            let name_of = |p: &(Text, Text)| -> Text {
                let pos = order.iter().position(|&ix| pairs[ix] == *p).unwrap();
                cs(&format!("{FRESH}{pos}"))
            };
            let mut values: Vec<((Text, Text), Text)> = vec![];
            for (c, stop, a, b) in &found {
                let inner = cast.match_at(clean, *c).unwrap()[1].unwrap();
                if !values.iter().any(|(k, _)| k.0 == *a && k.1 == *b) {
                    values.push(((a.clone(), b.clone()), strip(slice(source, inner + 1, stop - 1)).to_vec()));
                }
            }
            let mut declared = vec![];
            for position in 0..order.len() {
                declared.extend(cs("\n    "));
                declared.extend_from_slice(&kind);
                declared.extend(cs(&format!(" {FRESH}{position};")));
            }
            let mut assigned = vec![];
            for &ix in &order {
                assigned.extend(name_of(&pairs[ix]));
                assigned.extend(cs(" = "));
                assigned.extend_from_slice(&values.iter().find(|(k, _)| *k == pairs[ix]).unwrap().1);
                assigned.extend(cs(";\n"));
                assigned.extend_from_slice(&indent);
            }
            let mut edits: Vec<Edit> = vec![(part.opening + 1, part.opening + 1, declared), (start, start, assigned)];
            for (c, stop, a, b) in &found {
                edits.push((*c, *stop, name_of(&(a.clone(), b.clone()))));
            }
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_difference_locals.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}
