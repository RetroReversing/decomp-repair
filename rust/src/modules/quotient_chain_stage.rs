//! quotient_chain_stage.py: a quotient divided again after a shift, staged through a local.
//! `None` (keep the Python): no `{` after the function's start (Python raises), or a divisor too large for an i64 / a
//! non-ASCII digit in the divisor (Python reads Unicode digits and big integers).
use super::{cs, rx};
use crate::modules::csource;
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

fn pat(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    csource::sl(t, a, b)
}

/// `_open(text, close)`: the index of the `(` that matches the `)` at `close`.
fn open(text: &[char], close: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in (0..=close).rev() {
        if text[i] == ')' {
            depth += 1;
        } else if text[i] == '(' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// `_top_division(inner)`: `Ok(Some((dividend, divisor, suffix)))`, `Ok(None)` for Python's None, `Err` out of domain.
fn top_division(inner: &[char]) -> Result<Option<(Text, i64, Text)>, ()> {
    let mut inner = csource::strip(inner);
    while inner.first() == Some(&'(') && inner.last() == Some(&')') && open(inner, inner.len() - 1) == Some(0) {
        inner = csource::strip(&inner[1..inner.len() - 1]);
    }
    let mut depth = 0i64;
    for i in (0..inner.len()).rev() {
        let ch = inner[i];
        if ch == ')' {
            depth += 1;
        }
        if ch == '(' {
            depth -= 1;
        }
        if ch == '/' && depth == 0 {
            let tail = csource::strip(&inner[i + 1..]);
            if tail.iter().any(|c| !c.is_ascii()) {
                return Err(());
            }
            let mut digits = 0;
            while digits < tail.len() && tail[digits].is_ascii_digit() {
                digits += 1;
            }
            let rest = &tail[digits..];
            let ok = digits > 0 && (rest.is_empty() || (rest.len() == 1 && (rest[0] == 'u' || rest[0] == 'U')));
            if ok {
                // inner[i - 1:i] not in '/*' (empty slice at i == 0 is "in"), inner[i + 1:i + 2] likewise
                let before_ok = i > 0 && inner[i - 1] != '/' && inner[i - 1] != '*';
                let after_ok = i + 1 < inner.len() && inner[i + 1] != '/' && inner[i + 1] != '*';
                if before_ok && after_ok {
                    let n: i64 = st(&tail[..digits]).parse().map_err(|_| ())?;
                    return Ok(Some((csource::strip(&inner[..i]).to_vec(), n, rest.to_vec())));
                }
            }
            return Ok(None);
        }
    }
    Ok(None)
}

/// `_unsigned(dividend, clean_function)`.
fn unsigned(dividend: &[char], clean: &[char]) -> bool {
    if pat(r"\(\s*(?:u32|unsigned(?:\s+int)?|uint32_t)\s*\)").search(dividend, 0).is_some()
        || pat(r"\b\d+[uU]\b").search(dividend, 0).is_some()
    {
        return true;
    }
    let ids = pat(r"[A-Za-z_]\w*").find_all(dividend);
    let mut seen: Vec<String> = vec![];
    for m in ids {
        let n = st(&dividend[m[0].unwrap()..m[1].unwrap()]);
        if n == "sizeof" || seen.contains(&n) {
            continue;
        }
        let p = format!(r"\b(?:u32|uint32_t|unsigned(?:\s+int)?)\s+(?:\*\s*)*(?:[\w\s,*]*,\s*)?{n}\b");
        if pat(&p).search(clean, 0).is_some() {
            return true;
        }
        seen.push(n);
    }
    false
}

fn magic(d: i64) -> Option<&'static str> {
    match d {
        1000 => Some("0x10624dd3"),
        3 => Some("0xaaaaaaab"),
        5 | 10 => Some("0xcccccccd"),
        7 => Some("0x24924925"),
        _ => None,
    }
}

fn contains(hay: &str, needle: &str) -> bool {
    hay.contains(needle)
}

/// `_magic_ok(asm, first, second)`.
fn magic_ok(asm: &[char], first: i64, second: i64) -> bool {
    if asm.is_empty() {
        return true;
    }
    let text = st(asm).to_lowercase();
    [first, second].iter().all(|&d| magic(d).map_or(true, |m| contains(&text, m)))
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let mut quotient = cs("__repair_quotient");
    let names: Vec<Text> = pat(r"[A-Za-z_]\w*").find_all(&clean).iter().map(|m| clean[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    while names.contains(&quotient) {
        quotient.push('_');
    }
    let q = st(&quotient);
    let tail = pat(r">>\s*(\d{1,2})\s*\)\s*/\s*(\d+)([uU]?)(?![\w.])");
    let limited = &clean[..span.1.min(clean.len())];
    let mut pos = span.0;
    while let Some(hit) = tail.search(limited, pos) {
        pos = hit[1].unwrap();
        let (h0, h1) = (hit[0].unwrap(), hit[1].unwrap());
        let close = h0 + limited[h0..h1].iter().position(|&c| c == ')').unwrap();
        let Some(group) = open(&clean, close) else { continue };
        if group < span.0 {
            continue;
        }
        let div = match top_division(sl(&clean, group + 1, h0)) {
            Ok(Some(d)) => d,
            Ok(None) => continue,
            Err(()) => return None,
        };
        let (dividend, first, _) = div;
        let second: i64 = st(&clean[hit[4].unwrap()..hit[5].unwrap()]).parse().ok()?;
        if !limited[hit[2].unwrap()..hit[5].unwrap()].iter().all(|c| c.is_ascii()) {
            return None;
        }
        if first < 2 || second < 2 || !unsigned(&dividend, &clean[span.0..span.1]) || !magic_ok(asm, first, second) {
            continue;
        }
        let start = [';', '{', '}']
            .iter()
            .map(|&c| (span.0..group).rev().find(|&i| clean[i] == c).map_or(-1, |i| i as isize))
            .max()
            .unwrap()
            + 1;
        let start = start as usize;
        let head = sl(&clean, start, group);
        let ok = pat(r"\s*[\w.\[\]>*\-]+\s*=\s*\(*\s*\Z").match_at(head, 0).is_some();
        if !ok {
            continue;
        }
        let lead = sl(source, start, group);
        let ws: Vec<char> = lead.iter().copied().take_while(|&c| py_isspace(c)).collect();
        let indent: Text = match ws.iter().rposition(|&c| c == '\n') {
            Some(p) => ws[p + 1..].to_vec(),
            None => ws.clone(),
        };
        let suffix = st(&clean[hit[6].unwrap()..hit[7].unwrap()]);
        let shift = st(&clean[hit[2].unwrap()..hit[3].unwrap()]);
        let replacement = cs(&format!("(({q} / {second}{suffix}) >> {shift})"));
        let brace = source[span.0.min(source.len())..].iter().position(|&c| c == '{')? + span.0;
        let staged = join(&[&cs(&format!("\n{}{q} = ", st(&indent))), &dividend, &cs(&format!(" / {first};"))]);
        let new = join(&[
            sl(source, 0, brace + 1),
            &cs(&format!("\n  u32 {q};")),
            sl(source, brace + 1, start),
            &staged,
            sl(source, start, group),
            &replacement,
            sl(source, h1, usize::MAX),
        ]);
        return Some(vec![(cs("quotient_chain_stage"), new)]);
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "quotient_chain_stage.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(variants(&text(a[0]), &text(a[1]), &asm).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
