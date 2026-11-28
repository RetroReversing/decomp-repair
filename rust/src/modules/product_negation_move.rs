//! product_negation_move.py: where the negation of a product by a constant sits: `e * -K`, `(-e) * K` or `-(e * K)`.
//! The helpers it imports from product_split_sum (not yet ported when this was written) are private copies below.
//! Domain: an integer literal such as `08` (Python's `int(text, 0)` raises) answers `ni`; values beyond 2^100 saturate.
use super::csource::{strip, sub_with};
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};
use crate::scan::{py_isalnum, py_isspace};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;

const FAMILY: &str = "product_negation_move";
const LIMIT: usize = 12;
const MAX_OPERAND: usize = 120;
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const TYPES: &str = r"(?:[us](?:8|16|32|64)|int|short|char|long|unsigned|signed|f32|f64|float|double)";

thread_local! { static BAD: Cell<bool> = Cell::new(false); }

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn re(cell: &'static OnceLock<Regex>, p: &str, flags: u32) -> &'static Regex {
    cell.get_or_init(|| rx(&[&cs(p)], flags))
}

/// `int(text, 0) >= 2` for a `NUM` match; flags `BAD` when Python's `int` would raise.
fn factor(t: &[char]) -> bool {
    let mut v: i128 = 0;
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        for c in &t[2..] {
            v = v.saturating_mul(16).saturating_add(c.to_digit(16).unwrap_or(0) as i128).min(1 << 100);
        }
    } else {
        if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
            BAD.with(|b| b.set(true));
        }
        for c in t {
            v = v.saturating_mul(10).saturating_add(c.to_digit(10).unwrap_or(0) as i128).min(1 << 100);
        }
    }
    v >= 2
}

fn skip(t: &[char], mut i: usize) -> usize {
    while i < t.len() && py_isspace(t[i]) {
        i += 1;
    }
    i
}

/// `(char, index)` of the last non-blank character before `index` (`None`, -1 when there is none).
fn prev_char(t: &[char], index: usize) -> (Option<char>, isize) {
    let mut i = index as isize - 1;
    while i >= 0 && py_isspace(t[i as usize]) {
        i -= 1;
    }
    if i >= 0 { (Some(t[i as usize]), i) } else { (None, -1) }
}

fn unary_ok(c: Option<char>) -> bool {
    c.map_or(true, |c| "(,=<>?:[{;}|^!~".contains(c))
}
fn before_ok(c: Option<char>) -> bool {
    c.map_or(true, |c| "(,=+-<>?:[{;}|^!~".contains(c))
}

fn group_start(t: &[char], close: usize) -> Option<usize> {
    let mut depth = 0;
    for i in (0..=close).rev() {
        if t[i] == ')' {
            depth += 1;
        } else if t[i] == '(' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn group_end(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0;
    for i in open..t.len() {
        if t[i] == '(' {
            depth += 1;
        } else if t[i] == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

fn is_word_start_end(t: &[char]) -> Option<Text> {
    static R: OnceLock<Regex> = OnceLock::new();
    let m = re(&R, r"([A-Za-z_]\w*)\s*$", 0).search(t, 0)?;
    Some(t[m[2].unwrap()..m[3].unwrap()].to_vec())
}

fn binds_alone(t: &[char], start: usize) -> bool {
    let (c, i) = prev_char(t, start);
    if let Some(ch) = c {
        if (ch == '-' || ch == '+') && i > 0 && t[i as usize - 1] == ch {
            return false;
        }
        if ch == '&' {
            return false;
        }
        if ch == ')' || py_isalnum(ch) || ch == '_' {
            return is_word_start_end(&t[..i as usize + 1]).is_some_and(|w| w == cs("return")) && ch != ')';
        }
    }
    before_ok(c)
}

fn chain() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"[A-Za-z_]\w*(?:\s*(?:\.|->)\s*[A-Za-z_]\w*|\s*\[[^\[\]]*\])*", 0)
}

fn cast_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| rx(&[&cs(&format!(r"\(\s*{TYPES}(?:\s+{TYPES})*(?:\s*\*+)?\s*\)\s*"))], 0))
}

fn operand_before(t: &[char], star: usize) -> Option<(usize, usize)> {
    let (c, i) = prev_char(t, star);
    let c = c?;
    let i = i as usize;
    if c == ')' {
        let open = group_start(t, i)?;
        let head = &t[..open];
        static W: OnceLock<Regex> = OnceLock::new();
        if re(&W, r"[A-Za-z_]\w*\s*$", 0).search(head, 0).is_some() {
            return None;
        }
        static CB: OnceLock<Regex> = OnceLock::new();
        let cb = CB.get_or_init(|| rx(&[&cs(&format!(r"\(\s*{TYPES}(?:\s+{TYPES})*(?:\s*\*+)?\s*\)\s*$"))], 0));
        let start = cb.search(head, 0).map_or(open, |m| m[0].unwrap());
        return if binds_alone(t, start) { Some((start, i + 1)) } else { None };
    }
    if c == ']' || py_isalnum(c) || c == '_' {
        for m in chain().find_all(&t[..i + 1]) {
            let (ms, me) = (m[0].unwrap(), m[1].unwrap());
            if me == i + 1 && (ms == 0 || !(py_isalnum(t[ms - 1]) || "_.>".contains(t[ms - 1]))) {
                return if binds_alone(t, ms) { Some((ms, i + 1)) } else { None };
            }
        }
    }
    None
}

fn operand_after(t: &[char], index: usize) -> Option<(usize, usize)> {
    let i = skip(t, index);
    let cast = cast_re().match_at(t, i);
    let j = cast.as_ref().map_or(i, |m| m[1].unwrap());
    if j < t.len() && t[j] == '(' {
        let end = group_end(t, j)?;
        return Some((i, end));
    }
    if cast.is_some() {
        return None;
    }
    let m = chain().match_at(t, i)?;
    Some((m[0].unwrap(), m[1].unwrap()))
}

fn words(t: &[char]) -> BTreeSet<Text> {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"[A-Za-z_]\w*", 0).find_all(t).into_iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn pure(operand: &[char], floats: &BTreeSet<Text>, volatiles: &BTreeSet<Text>) -> bool {
    static A: OnceLock<Regex> = OnceLock::new();
    static B: OnceLock<Regex> = OnceLock::new();
    static I: OnceLock<Regex> = OnceLock::new();
    let removed = super::csource::sub(re(&A, r"\([su](?:8|16|32|64)\)|\(int\)", 0), operand, &[]);
    let mut plain = vec![];
    let mut i = 0;
    while i < removed.len() {
        if removed[i] == '-' && removed.get(i + 1) == Some(&'>') {
            plain.push('.');
            i += 2;
        } else {
            plain.push(removed[i]);
            i += 1;
        }
    }
    let shifts = super::csource::sub(re(&B, r"<<|>>", 0), &plain, &cs(" "));
    if operand.len() > MAX_OPERAND
        || re(&I, r"\+\+|--|[A-Za-z_]\w*\s*\(|[=<>!?,]|&&|\|\||\bsizeof\b|\bvolatile\b|\d\.\d|\d[fF]\b", 0).search(&shifts, 0).is_some()
    {
        return false;
    }
    words(operand).iter().all(|w| !floats.contains(w) && !volatiles.contains(w))
}

fn mask(source: &[char]) -> Text {
    static C: OnceLock<Regex> = OnceLock::new();
    static P: OnceLock<Regex> = OnceLock::new();
    let blank = |t: &[char], m: &[Option<usize>]| -> Text {
        t[m[0].unwrap()..m[1].unwrap()].iter().map(|&c| if c == '\n' { '\n' } else { ' ' }).collect()
    };
    let text = sub_with(re(&C, r"/\*.*?\*/|//[^\n]*", DOTALL), source, blank);
    sub_with(re(&P, r"^[ \t]*#(?:[^\n\\]|\\\n)*", MULTILINE), &text, blank)
}

fn unary_before(t: &[char], i: usize) -> Option<usize> {
    let (c, j) = prev_char(t, i);
    if c != Some('-') {
        return None;
    }
    let (before, _) = prev_char(t, j as usize);
    if unary_ok(before) { Some(j as usize) } else { None }
}

fn whole_operand(t: &[char]) -> bool {
    let t = strip(t);
    match operand_after(t, 0) {
        Some((0, e)) => !t.is_empty() && e == t.len() && t[0] != '-',
        _ => false,
    }
}

fn literal_ok(t: &[char], end: usize) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"\s*(?:[.(\[\w]|\*=)", 0).match_at(t, end).is_none()
}

fn group_inner(t: &[char], open: usize) -> Option<(Text, usize)> {
    let end = group_end(t, open)?;
    Some((t[open + 1..end - 1].to_vec(), end))
}

fn lstrip(t: &[char]) -> &[char] {
    let n = t.iter().take_while(|&&c| py_isspace(c)).count();
    &t[n..]
}

fn neg_literal_before(t: &[char], star: usize) -> Option<(usize, Text)> {
    let (_, i) = prev_char(t, star);
    if i < 0 {
        return None;
    }
    let i = i as usize;
    let closing = t[i] == ')';
    let head = if closing { &t[..i] } else { &t[..i + 1] };
    let m = rx(&[&cs(if closing { r"(\(\s*)" } else { r"()" }), &cs(&format!(r"-\s*({NUM})\s*$"))], 0).search(head, 0)?;
    let k = head[m[4].unwrap()..m[5].unwrap()].to_vec();
    if !factor(&k) {
        return None;
    }
    let start;
    if closing {
        start = m[0].unwrap();
    } else {
        start = m[0].unwrap() + (m[3].unwrap() - m[2].unwrap());
        let (before, _) = prev_char(t, start);
        if !unary_ok(before) {
            return None;
        }
    }
    static A: OnceLock<Regex> = OnceLock::new();
    static R: OnceLock<Regex> = OnceLock::new();
    if re(&A, r"[A-Za-z_]\w*\s*$", 0).search(&t[..start], 0).is_some() && re(&R, r"\breturn\s*$", 0).search(&t[..start], 0).is_none() {
        return None;
    }
    Some((start, k))
}

fn neg_literal_after(t: &[char], index: usize) -> Option<(usize, Text)> {
    let i = skip(t, index);
    let paren = i < t.len() && t[i] == '(';
    let r = if paren { format!(r"\(\s*-\s*({NUM})\s*\)") } else { format!(r"-\s*({NUM})(?![\w.])") };
    let m = rx(&[&cs(&r)], 0).match_at(t, i)?;
    let k = t[m[2].unwrap()..m[3].unwrap()].to_vec();
    if !factor(&k) {
        return None;
    }
    if literal_ok(t, m[1].unwrap()) { Some((m[1].unwrap(), k)) } else { None }
}

type Site = (usize, usize, Text, Text, &'static str);

fn find_sites(t: &[char], floats: &BTreeSet<Text>, volatiles: &BTreeSet<Text>) -> Vec<Site> {
    let mut found: Vec<Site> = vec![];
    static FT: OnceLock<Regex> = OnceLock::new();
    let mut add = |a: usize, b: usize, operand: &[char], k: &[char], own: &'static str| {
        let stripped = strip(operand);
        let inner = if stripped.first() == Some(&'(') { lstrip(&stripped[1..]) } else { stripped };
        let ok = inner.first() != Some(&'-')
            && re(&FT, r"\b(?:f32|f64|float|double)\b|\d\.\d|\d[fF]\b", 0).search(operand, 0).is_none()
            && pure(operand, floats, volatiles);
        if ok && !found.iter().any(|f| f.0 == a && f.1 == b) {
            found.push((a, b, stripped.to_vec(), k.to_vec(), own));
        }
    };
    static STAR: OnceLock<Regex> = OnceLock::new();
    static AFTER: OnceLock<Regex> = OnceLock::new();
    static BEFORE: OnceLock<Regex> = OnceLock::new();
    static DOT: OnceLock<Regex> = OnceLock::new();
    let star_re = re(&STAR, r"(?<![*=/<>&|^+\-%!])\*(?![*=])", 0);
    let lit_re = AFTER.get_or_init(|| rx(&[&cs(&format!(r"\s*({NUM})(?![\w.])"))], 0));
    let nb_re = BEFORE.get_or_init(|| rx(&[&cs(&format!(r"(?<![\w.])({NUM})$"))], 0));
    let dot = re(&DOT, r"\s*[.(\[]", 0);
    for m in star_re.find_all(t) {
        let star = m[0].unwrap();
        // e * -K, e * (-K)
        let after = neg_literal_after(t, star + 1);
        let span = operand_before(t, star);
        if let (Some(after), Some(span)) = (&after, span) {
            if binds_alone(t, span.0) && unary_before(t, span.0).unwrap_or(0) == 0 {
                add(span.0, after.0, &t[span.0..span.1], &after.1, "mul_neg");
            }
        }
        // -K * e, (-K) * e
        let lit = neg_literal_before(t, star);
        let right = operand_after(t, star + 1);
        if let (Some(lit), Some(right)) = (&lit, right) {
            if dot.match_at(t, right.1).is_none() {
                let start = lit.0;
                if !(t[start] == '(' && !binds_alone(t, start)) {
                    add(start, right.1, &t[right.0..right.1], &lit.1, "mul_neg");
                }
            }
        }
        // (-e) * K, -e * K
        if let Some(la) = lit_re.match_at(t, star + 1) {
            let k = t[la[2].unwrap()..la[3].unwrap()].to_vec();
            let la_end = la[1].unwrap();
            if factor(&k) && literal_ok(t, la_end) {
                if let Some((start, end)) = operand_before(t, star) {
                    if t[end - 1] == ')' && t[start] == '(' {
                        let inner = &t[start + 1..end - 1];
                        let li = lstrip(inner);
                        if li.first() == Some(&'-') && whole_operand(&li[1..]) && binds_alone(t, start) {
                            add(start, la_end, &li[1..], &k, "neg_mul");
                        }
                    }
                    if let Some(minus) = unary_before(t, start) {
                        if binds_alone(t, minus + 1) {
                            add(minus, la_end, &t[start..end], &k, "neg_mul");
                        }
                    }
                }
            }
        }
        // K * (-e), K * -e
        let (c, i) = prev_char(t, star);
        let nb = if c.is_some_and(py_isalnum) { nb_re.search(&t[..i as usize + 1], 0) } else { None };
        if let Some(nb) = nb {
            let nbs = nb[0].unwrap();
            let nk = t[nb[2].unwrap()..nb[3].unwrap()].to_vec();
            if factor(&nk) && binds_alone(t, nbs) {
                let j = skip(t, star + 1);
                if j < t.len() && t[j] == '(' {
                    if let Some((inner, end)) = group_inner(t, j) {
                        let li = lstrip(&inner);
                        if li.first() == Some(&'-') && whole_operand(&li[1..]) {
                            add(nbs, end, &li[1..], &nk, "neg_mul");
                        }
                    }
                } else if j < t.len() && t[j] == '-' && t.get(j + 1) != Some(&'-') {
                    if let Some(right) = operand_after(t, j + 1) {
                        if dot.match_at(t, right.1).is_none() {
                            add(nbs, right.1, &t[right.0..right.1], &nk, "neg_mul");
                        }
                    }
                }
            }
        }
    }
    // -(e * K), -(K * e)
    static NP: OnceLock<Regex> = OnceLock::new();
    static NT: OnceLock<Regex> = OnceLock::new();
    static FM: OnceLock<Regex> = OnceLock::new();
    let after_group = re(&NT, r"\s*[.\[]", 0);
    let fullnum = FM.get_or_init(|| rx(&[&cs(NUM), &cs(r"\Z")], 0));
    for m in re(&NP, r"-\s*\(", 0).find_all(t) {
        let minus = m[0].unwrap();
        if !unary_ok(prev_char(t, minus).0) || (minus >= 1 && t[minus - 1] == '-') {
            continue;
        }
        let open = m[1].unwrap() - 1;
        let Some((inner, end)) = group_inner(t, open) else { continue };
        if after_group.match_at(t, end).is_some() {
            continue;
        }
        let (mut depth, mut stars) = (0i32, vec![]);
        for (n, &c) in inner.iter().enumerate() {
            depth += (c == '(') as i32 - (c == ')') as i32;
            if c == '*' && depth == 0 && !(n >= 1 && inner[n - 1] == '*') && !matches!(inner.get(n + 1), Some('*') | Some('=')) {
                stars.push(n);
            }
        }
        if stars.len() != 1 {
            continue;
        }
        let left = strip(&inner[..stars[0]]).to_vec();
        let right = strip(&inner[stars[0] + 1..]).to_vec();
        for (operand, literal) in [(&left, &right), (&right, &left)] {
            if fullnum.match_at(literal, 0).is_some() && factor(literal) && whole_operand(operand) {
                add(minus, end, operand, literal, "neg_prod");
                break;
            }
        }
    }
    found.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    found
}

fn spell(kind: &str, operand: &[char], k: &[char]) -> Text {
    if kind == "mul_neg" {
        return cat(&[operand, &cs(" * -"), k]);
    }
    let neg = if operand.first() == Some(&'-') { cat(&[&cs("("), operand, &cs(")")]) } else { operand.to_vec() };
    if kind == "neg_mul" {
        return cat(&[&cs("(-"), &neg, &cs(") * "), k]);
    }
    cat(&[&cs("(-("), operand, &cs(" * "), k, &cs("))")])
}

fn findall_group(r: &Regex, t: &[char]) -> BTreeSet<Text> {
    r.find_all(t).into_iter().map(|m| t[m[2].unwrap()..m[3].unwrap()].to_vec()).collect()
}

/// `variants(source, name=None, header=None)`; `None` when Python's `int()` raises on a literal.
pub fn variants(source: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    BAD.with(|b| b.set(false));
    let text = mask(source);
    static FD: OnceLock<Regex> = OnceLock::new();
    static VO: OnceLock<Regex> = OnceLock::new();
    let both = cat(&[header, &cs("\n"), &text]);
    let floats = findall_group(re(&FD, r"\b(?:f32|f64|float|double)\s+\**\s*([A-Za-z_]\w*)", 0), &both);
    let volatiles = findall_group(re(&VO, r"\bvolatile\b[^;{}]*?\b([A-Za-z_]\w*)\s*(?:[;,=\[)]|$)", 0), &both);
    let sites = find_sites(&text, &floats, &volatiles);
    if BAD.with(|b| b.get()) {
        return None;
    }
    let sites: Vec<&Site> = sites
        .iter()
        .enumerate()
        .filter(|(i, s)| !sites.iter().enumerate().any(|(j, o)| j != *i && o.0 <= s.0 && s.1 <= o.1))
        .map(|(_, s)| s)
        .collect();
    if sites.is_empty() {
        return Some(vec![]);
    }
    let apply = |chosen: &[&Site], kind: &str| -> Text {
        let mut out = source.to_vec();
        let mut c: Vec<&&Site> = chosen.iter().collect();
        c.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        for s in c.iter().rev() {
            let (a, b) = (s.0.min(out.len()), s.1.min(out.len()));
            out = cat(&[&out[..a], &spell(kind, &s.2, &s.3), &out[b..]]);
        }
        out
    };
    let mut kids: Vec<Text> = vec![];
    for kind in ["mul_neg", "neg_mul", "neg_prod"] {
        let changed: Vec<&Site> = sites.iter().filter(|s| s.4 != kind).copied().collect();
        for s in &changed {
            kids.push(apply(&[*s], kind));
        }
        if changed.len() > 1 {
            kids.push(apply(&changed, kind));
        }
    }
    let mut unique: Vec<Text> = vec![];
    for k in kids {
        if !unique.contains(&k) {
            unique.push(k);
        }
    }
    Some(unique.into_iter().filter(|s| s != source).take(LIMIT).map(|s| (cs(FAMILY), s)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "product_negation_move.variants" => {
            let header = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            Some(variants(&text(a[0]), &header).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
