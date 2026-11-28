//! dividend_in_place.py: a quotient or remainder taken in the variable that holds its dividend. `None` where Python
//! raises (`int(offset, 0)` of a literal with leading zeros, or a huge one).
use super::integer_repair_support::{edit, locals_for, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, rstrip};
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "dividend_in_place";
const LIMIT: usize = 12;
const HOISTS: usize = 2;
const LOCAL: &str = "repair_dividend";

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone)]
enum Field {
    Off(i128),
    Name(Text),
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

fn opening_of(clean: &[char], close: usize, lo: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut at = close;
    while at > lo {
        depth += (clean[at] == ')') as i64 - (clean[at] == '(') as i64;
        if depth == 0 {
            return Some(at);
        }
        at -= 1;
    }
    None
}

fn statements(part: &View) -> Vec<(usize, usize)> {
    let (clean, mut out, mut depth, mut start) = (&part.clean, vec![], 0i64, part.opening + 1);
    for at in part.opening + 1..part.end - 1 {
        let c = clean[at];
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
        } else if depth == 0 && (c == ';' || c == '{' || c == '}') {
            if c == ';' {
                let mut first = start;
                while py_isspace(clean[first]) {
                    first += 1;
                }
                out.push((first, at + 1));
            }
            start = at + 1;
        }
    }
    out
}

fn pure(text: &[char]) -> bool {
    let calls = re(&format!(r"({IDENT})\s*\(")).find_all(text);
    for c in calls {
        let n = st(group(text, &c, 1));
        if n != "M2C_FIELD" && n != "sizeof" {
            return false;
        }
    }
    re(r"\+\+|--|(?<![=!<>])=(?!=)|\.\d|\d\.|\b(?:f32|f64|float|double)\b").search(text, 0).is_none()
}

fn fields(text: &[char]) -> Option<BTreeSet<Field>> {
    let mut set = BTreeSet::new();
    for m in re(&format!(r"M2C_FIELD\s*\([^;]*?,\s*({NUMBER})\s*\)")).find_all(text) {
        let g = group(text, &m, 1);
        let mut e = g.len();
        while e > 0 && "uUlL".contains(g[e - 1]) {
            e -= 1;
        }
        let v = match super::wave3_m_util::int0(&g[..e]) {
            Ok(Some(v)) => i128::try_from(v).ok()?,
            _ => return None,
        };
        set.insert(Field::Off(v));
    }
    for m in re(&format!(r"(?:->|\.)\s*({IDENT})")).find_all(text) {
        set.insert(Field::Name(group(text, &m, 1).to_vec()));
    }
    Some(set)
}

/// `Some(None)` when the statement is no constant store; `None` where Python raises.
fn constant_store(text: &[char]) -> Option<Option<BTreeSet<Field>>> {
    let Some(h) = full(&format!(r"([^=;{{}}]+?)\s*=\s*-?{NUMBER}\s*;"), text) else { return Some(None) };
    let left = group(text, &h, 1);
    if re(r"->|\.|M2C_FIELD").search(left, 0).is_none() || !pure(left) {
        return Some(None);
    }
    fields(left).map(Some)
}

fn indent(source: &[char], at: usize) -> Text {
    let line = &source[(super::csource::rfind_char(source, '\n', at) + 1) as usize..at];
    if strip(line).is_empty() { line.to_vec() } else { vec![] }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    if re(LOCAL).search(clean, 0).is_some() {
        return Some(vec![]);
    }
    let mut out = vec![];
    let stmts = statements(&part);
    let local_names: Vec<Text> = locals_for(&part).iter().map(|d| d.name(&part).to_vec()).collect();
    let unsigned: Vec<Text> = re(&format!(r"\b(?:u32|unsigned(?:\s+int)?)\s+({IDENT})"))
        .find_all(clean)
        .iter()
        .map(|m| group(clean, m, 1).to_vec())
        .collect();
    let operation = re(&format!(r"\)\s*([%/])(?![=/*])\s*({NUMBER})(?![\w.])"));
    let heads = re(&format!(r"(?:if|for|while|do|else|switch|case|default)\b|{IDENT}\s*:(?!:)"));
    for hit in finditer(&operation, clean, part.opening + 1, part.end) {
        let close = hit[0].unwrap();
        let opening = opening_of(clean, close, part.opening);
        let before: Text = match opening {
            Some(o) => rstrip(&clean[part.opening.max(o.saturating_sub(40))..o]).to_vec(),
            None => vec![],
        };
        let Some(opening) = opening else { continue };
        if before.last() == Some(&')') || re(r"(?<!\w)(?!return$)\w+$").search(&before, 0).is_some() {
            continue;
        }
        let inner = strip(&clean[opening + 1..close]);
        if re(r"[\w)\]]\s*(?:\+|-(?!>))").search(inner, 0).is_none() || !pure(inner) {
            continue;
        }
        let Some(at) = stmts.iter().position(|&(f, e)| f <= opening && opening < e) else { continue };
        let (first, end) = stmts[at];
        if heads.match_at(clean, first).is_some() {
            continue;
        }
        let dividend = strip(&source[opening + 1..close]).to_vec();
        let (op, k) = (group(clean, &hit, 1).to_vec(), group(clean, &hit, 2).to_vec());
        let pad = indent(source, first);
        let gap: Text = if pad.is_empty() { vec![' '] } else { let mut g = vec!['\n']; g.extend_from_slice(&pad); g };
        let whole = full(&format!(r"({IDENT})\s*=\s*"), &clean[first..opening]);
        if let Some(w) = whole {
            let wn = group(&clean[first..opening], &w, 1).to_vec();
            if local_names.contains(&wn) && strip(&clean[hit[1].unwrap()..end]) == [';'] {
                let mut t = wn.clone();
                t.extend(cs(" = "));
                t.extend_from_slice(&dividend);
                t.push(';');
                t.extend_from_slice(&gap);
                t.extend_from_slice(&wn);
                t.push(' ');
                t.extend_from_slice(&op);
                t.extend(cs("= "));
                t.extend_from_slice(&k);
                t.push(';');
                out.push((FAMILY.to_string(), edit(source, &[(first, end, t)])));
                continue;
            }
        }
        let idents: Vec<Text> = re(IDENT).find_all(inner).iter().map(|m| group(inner, m, 0).to_vec()).collect();
        let kind = if unsigned.iter().any(|u| idents.contains(u)) { "u32" } else { "s32" };
        let declaration = (part.opening + 1, part.opening + 1, cs(&format!("\n    {kind} {LOCAL};")));
        let mut lines = cs(LOCAL);
        lines.extend(cs(" = "));
        lines.extend_from_slice(&dividend);
        lines.push(';');
        lines.extend_from_slice(&gap);
        lines.extend(cs(LOCAL));
        lines.push(' ');
        lines.extend_from_slice(&op);
        lines.extend(cs("= "));
        lines.extend_from_slice(&k);
        lines.push(';');
        lines.extend_from_slice(&gap);
        let mut spots = vec![first];
        let read = fields(inner)?;
        let lo = (at as isize - 1 - HOISTS as isize).max(-1);
        let mut earlier = at as isize - 1;
        while earlier > lo {
            let (s, stop) = stmts[earlier as usize];
            let written = match constant_store(&clean[s..stop])? {
                Some(w) => w,
                None => break,
            };
            if written.intersection(&read).next().is_some() || !strip(&clean[stop..*spots.last().unwrap()]).is_empty() {
                break;
            }
            spots.push(s);
            earlier -= 1;
        }
        for spot in spots {
            out.push((
                FAMILY.to_string(),
                edit(source, &[declaration.clone(), (spot, spot, lines.clone()), (opening, hit[1].unwrap(), cs(LOCAL))]),
            ));
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dividend_in_place.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
