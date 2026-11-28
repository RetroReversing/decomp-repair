//! field_extract_scale_split.py: two scaled fields of one packed index, written as plain extractions then in-place scales.
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::Regex;

const FAMILY: &str = "field_extract_scale_split";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uU]?";

fn value() -> String {
    format!(r"(?:\(\s*(?:u16|u32|s32|unsigned(?:\s+(?:short|int))?)\s*\)\s*)?(?P<value>{IDENT})")
}
fn low_re() -> Regex {
    rx(&[&cs(&format!(r"^\(\s*{}\s*&\s*(?P<mask>{NUMBER})\s*\)\s*(?P<op>\*|<<)\s*(?P<scale>{NUMBER})$", value()))], 0)
}
fn high_re() -> Regex {
    rx(&[&cs(&format!(r"^\(\s*{}\s*>>\s*(?P<shift>{NUMBER})\s*\)\s*(?P<op>\*|<<)\s*(?P<scale>{NUMBER})$", value()))], 0)
}

/// `_number`; `Err`: Python raises (`010`) or the value is beyond 128 bits.
fn number(t: &[char]) -> Result<u128, ()> {
    let t = &t[..t.iter().rposition(|&c| c != 'u' && c != 'U').map_or(0, |p| p + 1)];
    int0(t)?.ok_or(())
}

/// One matched field: the expression text and the captures of LOW or HIGH (1 value, 2 mask|shift, 3 op, 4 scale).
struct Field { expr: Vec<char>, caps: Caps }
impl Field {
    fn g(&self, n: usize) -> Vec<char> { grp(&self.expr, &self.caps, n).unwrap().to_vec() }
}

struct Pair { first: (usize, usize, Vec<char>), second_end: usize, low: (Vec<char>, Field), high: (Vec<char>, Field) }

fn pairs(clean: &[char], lo: usize, hi: usize) -> Result<Vec<Pair>, ()> {
    let statement = rx(&[&cs(&format!(r"(?m)^(?P<indent>[ \t]*)(?P<target>{IDENT})[ \t]*=(?!=)[ \t]*(?P<expr>[^;\n]+);[ \t]*\n"))], 0);
    let (low_re, high_re) = (low_re(), high_re());
    let sts = finditer(&statement, clean, lo, hi);
    let mut out = vec![];
    for k in 1..sts.len() {
        let (first, second) = (&sts[k - 1], &sts[k]);
        if !strip(&clean[span(first, 0).1..span(second, 0).0.max(span(first, 0).1)]).is_empty() { continue; }
        let mut low: Option<(Vec<char>, Field)> = None;
        let mut high: Option<(Vec<char>, Field)> = None;
        for st in [first, second] {
            let expr = strip(grp(clean, st, 3).unwrap()).to_vec();
            let target = grp(clean, st, 2).unwrap().to_vec();
            if let Some(c) = low_re.match_at(&expr, 0) {
                low = Some((target, Field { expr, caps: c }));
            } else if let Some(c) = high_re.match_at(&expr, 0) {
                high = Some((target, Field { expr, caps: c }));
            }
        }
        let (Some((ln, l)), Some((hn, h))) = (low, high) else { continue };
        let v = l.g(1);
        if h.g(1) != v || ln == hn || v == ln || v == hn { continue; }
        let shift = number(&h.g(2))?;
        if shift >= 128 { return Err(()); }
        if number(&l.g(2))? != (1u128 << shift) - 1 { continue; }
        let (a, b) = span(first, 0);
        let indent = grp(clean, first, 1).unwrap().to_vec();
        out.push(Pair { first: (a, b, indent), second_end: span(second, 0).1, low: (ln, l), high: (hn, h) });
    }
    Ok(out)
}

fn retyped(body: &[char], names: &[&Vec<char>]) -> Option<Vec<char>> {
    let mut body = body.to_vec();
    for name in names {
        let re = rx(&[&cs(r"(?m)^([ \t]*)(?:(?:unsigned|signed)\s+)?(?:char|short|int|long|[su](?:8|16|32))(?:\s+int)?[ \t]+"),
                      &escape(name), &cs(r"[ \t]*;")], 0);
        let m = re.search(&body, 0)?;
        let (a, b) = span(&m, 0);
        let rep = join(&[grp(&body, &m, 1).unwrap(), &cs("u16 "), name, &cs(";")]);
        body = join(&[&body[..a], &rep, &body[b..]]);
    }
    Some(body)
}

/// `variants(source, name)`. `None`: Python raises (a mask like `010`) or a shift beyond 127 bits.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let mut result: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut seen: Vec<Vec<char>> = vec![source.to_vec()];
    for p in pairs(&clean, sp.0, sp.1).ok()? {
        let (ln, l) = (&p.low.0, &p.low.1);
        let (hn, h) = (&p.high.0, &p.high.1);
        let (value, indent) = (l.g(1), &p.first.2);
        let take = |n: &Vec<char>| -> Vec<char> {
            if n == ln { join(&[n, &cs(" = "), &value, &cs(" & "), &l.g(2), &cs(";")]) }
            else { join(&[n, &cs(" = "), &value, &cs(" >> "), &h.g(2), &cs(";")]) }
        };
        let scale = |n: &Vec<char>| -> Vec<char> {
            let part = if n == ln { l } else { h };
            join(&[n, &cs(" "), &part.g(3), &cs("= "), &part.g(4), &cs(";")])
        };
        for order in [[hn, ln], [ln, hn]] {
            let mut text = vec![];
            for line in [take(order[0]), take(order[1]), scale(order[0]), scale(order[1])] {
                text.extend_from_slice(indent);
                text.extend(line);
                text.push('\n');
            }
            let child = join(&[&source[..p.first.0], &text, &source[p.second_end..]]);
            let at = find(&child, name);
            let body = at.and_then(|at| retyped(&child[at.0..at.1], &order)).filter(|b| !b.is_empty());
            let typed = body.map(|b| { let at = at.unwrap(); join(&[&child[..at.0], &b, &child[at.1..]]) });
            for option in [typed, Some(child.clone())] {
                if let Some(o) = option {
                    if !o.is_empty() && !seen.contains(&o) {
                        seen.push(o.clone());
                        result.push((cs(FAMILY), o));
                    }
                }
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_extract_scale_split.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
