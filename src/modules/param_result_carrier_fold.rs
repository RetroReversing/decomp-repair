//! param_result_carrier_fold.py: a parameter m2c reused as the narrowed return value, folded back into the flag local it was copied from.
//! `None` (keep the Python): a constant Python's `int(text, 0)` rejects (leading zero) or one past 128 bits.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::wave3_m_util::{find_sub, finditer, fullmatch, grp, int0, span};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};

const FAMILY: &str = "param_result_carrier_fold";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";

type Text = Vec<char>;

fn re(p: &str, f: u32) -> Regex { rx(&[&cs(p)], f) }
fn st(t: &[char]) -> String { t.iter().collect() }

fn params(clean: &[char], opening: usize) -> Vec<Text> {
    let head = &clean[..opening];
    let a = head.iter().rposition(|&c| c == '(').map_or(0, |p| p + 1);
    let b = head.iter().rposition(|&c| c == ')');
    let inner: &[char] = match b { Some(b) if a < b => &head[a..b], Some(_) => &[], None => { let l = head.len(); if a < l.saturating_sub(1) { &head[a..l - 1] } else { &[] } } };
    re(&format!(r"({IDENT})\s*(?:,|$)"), 0).find_all(inner).iter().map(|m| grp(inner, m, 1).unwrap().to_vec()).collect()
}

fn blocks(text: &[char]) -> Vec<(usize, usize)> {
    let (mut stack, mut spans) = (vec![], vec![]);
    for (at, &ch) in text.iter().enumerate() {
        if ch == '{' { stack.push(at); } else if ch == '}' { if let Some(s) = stack.pop() { spans.push((s, at)); } }
    }
    spans
}

fn covers(spans: &[(usize, usize)], at: usize, copy: usize) -> bool {
    let mut best: Option<(usize, usize)> = None;
    for &s in spans {
        if s.0 < copy && copy < s.1 && best.map_or(true, |b| s.1 - s.0 < b.1 - b.0) { best = Some(s); }
    }
    best.map_or(false, |b| b.0 < at && at < b.1)
}

struct Set { start: usize, end: usize, text: Text, value: Text }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = part.body().to_vec();
    let base = part.opening + 1;
    let ret = re(&format!(r"\breturn\s+({IDENT})\s*;\s*}}\s*$"), 0);
    let Some(ending) = ret.search(&body, 0) else { return Some(vec![]) };
    let carrier = grp(&body, &ending, 1).unwrap().to_vec();
    if !params(&part.clean, part.opening).contains(&carrier) { return Some(vec![]); }
    let c = st(&carrier);
    let sets_re = re(&format!(r"^[ \t]*\b{c}\s*=\s*(.+?)\s*;[ \t]*\n?"), MULTILINE);
    let sets: Vec<Set> = sets_re.find_all(&body).iter().map(|m| {
        let (a, b) = span(m, 0);
        Set { start: a, end: b, text: body[a..b].to_vec(), value: grp(&body, m, 1).unwrap().to_vec() }
    }).collect();
    let init_pat = cs(&format!(r"\(?\s*({NUMBER})\s*\)?\s*&\s*({NUMBER})"));
    let init_of = |v: &[char]| fullmatch(&[init_pat.as_slice()], 0, v);
    let Some(first) = sets.iter().find(|m| init_of(&m.value).is_some()) else { return Some(vec![]) };
    let ending_start = ending[0].unwrap();
    let mut rest: Text = body[first.end.min(ending_start)..ending_start].to_vec();
    for m in &sets {
        if m.start >= first.end {
            if let Some(p) = find_sub(&rest, &m.text, 0) {
                let mut n = rest[..p].to_vec();
                n.extend_from_slice(&rest[p + m.text.len()..]);
                rest = n;
            }
        }
    }
    if re(&format!(r"\b{c}\b"), 0).search(&rest, 0).is_some() { return Some(vec![]); }
    let init = init_of(&first.value).unwrap();
    let const_txt: Text = grp(&first.value, &init, 1).unwrap().iter().copied().collect::<Text>();
    let trimmed: Text = {
        let mut t = const_txt.clone();
        while t.last().map_or(false, |c| "uUlL".contains(*c)) { t.pop(); }
        t
    };
    let constant = match int0(&trimmed) { Ok(Some(v)) => v, _ => return None };
    let mask = grp(&first.value, &init, 2).unwrap().to_vec();
    let arms: Vec<&Set> = sets.iter().filter(|m| m.start > first.start).collect();
    let copy_pat = cs(&format!(r"({IDENT})\s*&\s*{}", st(&escape(&mask))));
    let copies: Vec<Option<Text>> = arms.iter().map(|m| fullmatch(&[copy_pat.as_slice()], 0, &m.value).map(|c| grp(&m.value, &c, 1).unwrap().to_vec())).collect();
    if arms.is_empty() || copies.iter().any(|c| c.is_none()) { return Some(vec![]); }
    let local = copies[0].clone().unwrap();
    if copies.iter().any(|c| c.as_ref().unwrap() != &local) { return Some(vec![]); }
    let l = st(&local);
    if local == carrier || re(&format!(r"\b{l}\s*=\s*0*{constant}[uUlL]*\s*;"), 0).search(&body[..first.start], 0).is_none() { return Some(vec![]); }
    let spans = blocks(&body);
    let changes = re(&format!(r"\b{l}\s*(?:[-+*/&|^]|<<|>>)?=(?!=)|\b{l}\s*(?:\+\+|--)"), 0).find_all(&body[first.end..]);
    let jump = re(r"\b(?:return|goto|break|continue)\b", 0);
    for ch in &changes {
        let at = ch[0].unwrap() + first.end;
        let ok = arms.iter().filter(|a| a.start > at).any(|a| covers(&spans, at, a.start) && jump.search(&body[at..a.start], 0).is_none());
        if !ok { return Some(vec![]); }
    }
    let mut edits: Vec<Edit> = vec![(base + first.start, base + first.end, vec![])];
    for m in &arms { edits.push((base + m.start, base + m.end, vec![])); }
    edits.push((base + ending_start, base + ending[1].unwrap(), cs(&format!("return {l} & {};\n}}", st(&mask)))));
    let _ = finditer;
    Some(vec![(cs(FAMILY), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_result_carrier_fold.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
