//! sign_bias_block_divide.py: m2c's hand-written sign-bias block for a signed halving, written back as the signed division.
//! `variants` answers `None` ("keep the Python") where Python raises: a literal `int(text, 0)` rejects (a leading-zero
//! decimal) or one of more than 128 bits.
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, View, IDENT, NUMBER};
use super::pattern_repairs::{close, group, re, span, Edit};
use super::wave3_m_util::{fullmatch, int0, strip};
use super::cs;
use crate::pyre::Regex;

type Text = Vec<char>;

const LIMIT: usize = 6;

struct Site {
    start: usize,
    end: usize,
    load: Text,
    k: u128,
    shifts: Vec<(usize, usize)>,
    v: Text,
}

/// `_number(text)`: `int(text.rstrip('uUlL'), 0)`; `Err`: Python raises or the value is beyond 128 bits.
fn number(text: &[char]) -> Result<u128, ()> {
    let mut n = text.len();
    while n > 0 && "uUlL".contains(text[n - 1]) {
        n -= 1;
    }
    int0(&text[..n]).ok().flatten().ok_or(())
}

/// `_unit(expr)`: `expr` as an operand of `/`.
fn unit(expr: &[char]) -> Text {
    let expr = strip(expr);
    if fullmatch(&[&cs(IDENT)], 0, expr).is_some() {
        return expr.to_vec();
    }
    if expr.first() == Some(&'(') && close(expr, 0, '(', ')') == Some(expr.len()) {
        return expr.to_vec();
    }
    let mut out = vec!['('];
    out.extend_from_slice(expr);
    out.push(')');
    out
}

fn before_re() -> Regex {
    re(r"(?:[(\[,?:;{}=]|&&|\|\||(?<!&)&|(?<!\|)\||\^|[<>](?![<>])|\breturn)\s*$")
}

fn after_re() -> Regex {
    re(r"\s*(?:[,);\]?:}]|&&|\|\||==|!=|(?<!&)&(?!&)|\^|<=|>=|<(?!<)|>(?!>)|\|(?!\|))")
}

/// `_site(part, decl)`: `Err` where Python raises, `Ok(None)` for no site.
fn site(part: &View, decl: &Decl) -> Result<Option<Site>, ()> {
    let signed = r"(?:signed\s+)?(?:char|short|int)|s(?:8|16|32)";
    if fullmatch(&[&cs(signed)], 0, decl.type_(part)).is_none() {
        return Ok(None);
    }
    let uses = refs(part, decl);
    if uses.len() < 4 {
        return Ok(None);
    }
    let clean = &part.clean;
    let v: String = decl.name(part).iter().collect();
    let first = uses[0].0;
    if re(r"[;{})]\s*$").search(&clean[part.opening..first], 0).is_none() {
        return Ok(None);
    }
    let block = format!(
        r"if\s*\(\s*{v}\s*<\s*0\s*\)\s*(?:\{{\s*{v}\s*\+=\s*(?P<c1>{NUMBER})\s*;\s*\}}|{v}\s*\+=\s*(?P<c2>{NUMBER})\s*;)"
    );
    let head = re(&format!(r"{v}\s*=\s*(?P<e>[^;{{}}=]+?)\s*;\s*{block}"));
    let limited = &clean[..part.end.min(clean.len())];
    let Some(hit) = head.match_at(limited, first) else { return Ok(None) };
    let e = group(limited, &hit, head.names["e"]).to_vec();
    if strip(&e).is_empty() || re(r"(?<![<>=!])=(?!=)|\+\+|--").search(&e, 0).is_some() {
        return Ok(None);
    }
    let hit_end = hit[1].unwrap();
    let c = match hit[2 * head.names["c1"]] {
        Some(_) => number(group(limited, &hit, head.names["c1"]))?,
        None => number(group(limited, &hit, head.names["c2"]))?,
    };
    let shift_re = re(&format!(r"{v}\s*>>\s*(?P<k>{NUMBER})"));
    let (before, after) = (before_re(), after_re());
    let mut shifts = vec![];
    let mut k: Option<u128> = None;
    for &(us, _) in &uses {
        if us < hit_end {
            continue;
        }
        let Some(shift) = shift_re.match_at(clean, us) else { return Ok(None) };
        let lo = part.opening.max(us.saturating_sub(12));
        if before.search(&clean[lo..us], 0).is_none() {
            return Ok(None);
        }
        let shift_end = shift[1].unwrap();
        if after.match_at(clean, shift_end).is_none() {
            return Ok(None);
        }
        let width = number(group(clean, &shift, shift_re.names["k"]))?;
        if k.is_some() && k != Some(width) {
            return Ok(None);
        }
        k = Some(width);
        shifts.push((us, shift_end));
    }
    let Some(k) = k else { return Ok(None) };
    if shifts.is_empty() || !(1..=30).contains(&k) || c != (1u128 << k) - 1 {
        return Ok(None);
    }
    Ok(Some(Site { start: first, end: hit_end, load: e, k, shifts, v: v.chars().collect() }))
}

fn spelled(site: &Site, at_load: bool) -> Vec<Edit> {
    let divisor = 1u128 << site.k;
    let power: String = if divisor > 0x10 { format!("{divisor:#x}") } else { divisor.to_string() };
    let v: String = site.v.iter().collect();
    if at_load {
        let mut head: Text = format!("{v} = ").chars().collect();
        head.extend(unit(&site.load));
        head.extend(format!(" / {power};").chars());
        let mut out = vec![(site.start, site.end, head)];
        out.extend(site.shifts.iter().map(|&(a, b)| (a, b, site.v.clone())));
        out
    } else {
        let mut head: Text = format!("{v} = ").chars().collect();
        head.extend_from_slice(strip(&site.load));
        head.push(';');
        let mut out = vec![(site.start, site.end, head)];
        out.extend(site.shifts.iter().map(|&(a, b)| (a, b, format!("{v} / {power}").chars().collect())));
        out
    }
}

/// `variants(source, name)`; `None`: keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if strip(part.body()).is_empty() {
        return Some(vec![]);
    }
    let mut sites = vec![];
    for decl in locals_for(&part) {
        if let Some(s) = site(&part, &decl).ok()? {
            sites.push(s);
        }
        if sites.len() == LIMIT {
            break;
        }
    }
    if sites.is_empty() {
        return Some(vec![]);
    }
    let mut out: Vec<Text> = vec![];
    for at_load in [true, false] {
        for s in &sites {
            out.push(edit(source, &spelled(s, at_load)));
        }
        if sites.len() > 1 {
            let all: Vec<Edit> = sites.iter().flat_map(|s| spelled(s, at_load)).collect();
            out.push(edit(source, &all));
        }
    }
    let mut seen: Vec<Text> = vec![];
    for child in out {
        if !seen.contains(&child) {
            seen.push(child);
        }
    }
    Some(seen.into_iter().filter(|c| c != source).map(|c| ("sign_bias_block_divide".to_string(), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sign_bias_block_divide.variants" => match variants(&text(a[0]), &text(a[1])) {
            None => Some("ni".into()),
            Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        },
        _ => None,
    }
}
