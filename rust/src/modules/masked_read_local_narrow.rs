//! masked_read_local_narrow.py: a word local read through `& 0xFF` / `& 0xFFFF`, declared as the byte or halfword those
//! reads show. Complete; `ni` where the Python raises (`int(text, 0)` of a decimal with a leading zero, a missing body).
use super::case_temporary_repairs::mentions;
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, splice, Edit};
use super::wave3_m_util::int0;
use super::cs;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "masked_read_local_narrow";
const LIMIT: usize = 8;
const WORD_TYPES: [&str; 8] = ["s32", "int", "u32", "unsigned int", "signed int", "long", "unsigned long", "unsigned"];
const NUMBER: &str = r"(0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn width_of(mask: u128) -> Option<&'static str> {
    match mask {
        0xFF => Some("u8"),
        0xFFFF => Some("u16"),
        _ => None,
    }
}

/// `int(text, 0)`, `None` when it doesn't fit 128 bits (then it is no key of `WIDTHS` and larger than any mask).
fn value(t: &[char]) -> R<u128> {
    Ok(int0(t)?.unwrap_or(u128::MAX))
}

fn collapse(t: &[char]) -> Text {
    super::csource::sub(&re(r"\s+"), t, &[' '])
}

fn decl_regex() -> crate::pyre::Regex {
    re_m(r"^([ \t]*)((?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)([A-Za-z_]\w*)[ \t]*;[ \t]*\n")
}

/// `_narrow(clean, var, opening, end, decl)`: the type and the `& M` spans to drop, `Ok(None)` when not applicable.
fn narrow(clean: &[char], var: &[char], opening: usize, end: usize, decl: &Caps) -> R<Option<(&'static str, Vec<(usize, usize)>)>> {
    let kind_raw = group(clean, decl, 2);
    let removed = super::csource::sub(&re(r"\b(?:register|signed)\b"), kind_raw, &[]);
    let kind = st(strip(&collapse(&removed)));
    if !WORD_TYPES.contains(&kind.as_str()) || kind_raw.contains(&'*') || slice(clean, decl[0].unwrap(), decl[1].unwrap()).contains(&'[') {
        return Ok(None);
    }
    let read_re = re(&format!(r"\s*&\s*{NUMBER}(?![\w.])"));
    let masked_assign = re(&format!(r"\s*=(?!=)[^;{{}}]*?&\s*{NUMBER}\s*;"));
    let remasked = re(&format!(r"\s*(?:[-+*|^]\s*\w+\s*)*\)\s*&\s*{NUMBER}(?![\w.])"));
    let addr_re = re(r"(?:^|[(,=;{}?:])\s*&$");
    let bump = re(r"\s*(?:\+\+|--|(?:[-+*/%|&^]|<<|>>)=)");
    let assign = re(r"\s*=(?!=)");
    let stmt = re(r"(?:^|[;{}])$");
    let mut reads: Vec<(usize, usize, u128)> = vec![];
    let mut others: Vec<(usize, usize)> = vec![];
    let mut assigns: Vec<(usize, Option<u128>)> = vec![];
    for m in finditer(&mentions(var), clean, opening + 1, end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        if decl[0].unwrap() <= ms && ms < decl[1].unwrap() {
            continue;
        }
        let before = rstrip(slice(clean, opening.max(ms.saturating_sub(40)), ms));
        let after = slice(clean, me, end);
        let ends = |s: &str| before.ends_with(&cs(s)[..]);
        if ends("&") && !ends("&&") && addr_re.search(before, 0).is_some() {
            return Ok(None);
        }
        if bump.match_at(after, 0).is_some() || ends("++") || ends("--") {
            return Ok(None);
        }
        if assign.match_at(after, 0).is_some() {
            if stmt.search(before, 0).is_none() {
                return Ok(None);
            }
            let hit = masked_assign.match_at(after, 0);
            let v = match hit {
                Some(h) => Some(value(group(after, &h, 1))?),
                None => None,
            };
            assigns.push((ms, v));
            continue;
        }
        let hit = read_re.match_at(after, 0);
        if let Some(h) = &hit {
            let mask = value(group(after, h, 1))?;
            let last_ok = before.last().map_or(true, |c| "(=,[{;".contains(*c));
            if width_of(mask).is_some() && (last_ok || ends("return")) {
                reads.push((me, me + h[1].unwrap(), mask));
                continue;
            }
        }
        others.push((ms, me));
    }
    let distinct: Vec<u128> = reads.iter().fold(vec![], |mut acc, r| {
        if !acc.contains(&r.2) {
            acc.push(r.2);
        }
        acc
    });
    if reads.is_empty() || distinct.len() != 1 {
        return Ok(None);
    }
    let mask = reads[0].2;
    for &(start, stop) in &others {
        let again = remasked.match_at(&clean[..end.min(clean.len())], stop);
        if let Some(a) = again {
            if value(group(clean, &a, 1))? <= mask {
                continue;
            }
        }
        let earlier: Vec<Option<u128>> = assigns.iter().filter(|(at, _)| *at < start).map(|(_, v)| *v).collect();
        match earlier.last() {
            Some(Some(v)) if *v <= mask => {}
            _ => return Ok(None),
        }
    }
    Ok(Some((width_of(mask).unwrap(), reads.iter().map(|r| (r.0, r.1)).collect())))
}

/// `_without_copies(text, name, var)`: `Ok(None)` where the Python returns `None`.
fn without_copies(text: &[char], name: &[char], var: &[char]) -> R<Option<Text>> {
    let clean = blank(text);
    let span = find(text, name).ok_or(())?;
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{').ok_or(())?;
    let end = close(&clean, opening, '{', '}').filter(|&e| e != 0).ok_or(())?;
    let mut edits: Vec<Edit> = vec![];
    let bump = re(r"\s*(?:=(?!=)|\+\+|--|(?:[-+*/%|&^]|<<|>>)=)");
    let addr = re(r"[(,=]\s*&$");
    for decl in finditer(&decl_regex(), &clean, opening + 1, end) {
        let copy = group(&clean, &decl, 3).to_vec();
        if copy == var || !WORD_TYPES.contains(&st(strip(&collapse(group(&clean, &decl, 2)))).as_str()) {
            continue;
        }
        let ds = decl[0].unwrap();
        let de = decl[1].unwrap();
        let statement = re(&format!(r"(?<![\w.>]){}\s*=\s*\(?\s*{}\s*\)?\s*;", st(&copy), st(var)));
        let (mut sets, mut reads): (Vec<(usize, usize)>, Option<Vec<(usize, usize)>>) = (vec![], Some(vec![]));
        for m in finditer(&mentions(&copy), &clean, opening + 1, end) {
            let (ms, me) = (m[0].unwrap(), m[1].unwrap());
            if ds <= ms && ms < de {
                continue;
            }
            if let Some(f) = statement.match_at(&clean, ms) {
                sets.push((f[0].unwrap(), f[1].unwrap()));
            } else {
                let head = rstrip(&clean[..ms]);
                if bump.match_at(slice(&clean, me, end), 0).is_some() || head.ends_with(&['+', '+']) || head.ends_with(&['-', '-']) || addr.search(head, 0).is_some() {
                    reads = None;
                    break;
                }
                reads.as_mut().unwrap().push((ms, me));
            }
        }
        let Some(reads) = reads else { continue };
        if sets.is_empty() || reads.is_empty() || reads[0].0 < sets[0].0 {
            continue;
        }
        let later = slice(&clean, sets[0].1, end);
        if re(&format!(r"(?<![\w.>]){}\s*(?:=(?!=)|\+\+|--|(?:[-+*/%|&^]|<<|>>)=)", st(var))).search(later, 0).is_some() {
            continue;
        }
        edits.extend(sets.iter().map(|&(a, b)| (a, b, vec![])));
        edits.extend(reads.iter().map(|&(a, b)| (a, b, var.to_vec())));
        let semi = (group_end(&decl)..clean.len()).find(|&i| clean[i] == ';').ok_or(())?;
        edits.push((decl[4].unwrap(), semi + 1, vec![]));
    }
    if edits.is_empty() {
        return Ok(None);
    }
    edits.sort_by(|a, b| b.cmp(a));
    let mut text = text.to_vec();
    for (mut start, mut stop, new) in edits {
        if new.is_empty() {
            let left = text[..start.min(text.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let right = (stop.min(text.len())..text.len()).find(|&i| text[i] == '\n');
            if let Some(right) = right {
                if strip(slice(&text, left, start)).is_empty() && strip(slice(&text, stop, right)).is_empty() {
                    start = left;
                    stop = right + 1;
                }
            }
        }
        text = splice(text, &[(start, stop, new)]);
    }
    Ok(Some(text))
}

fn group_end(m: &Caps) -> usize {
    m[7].unwrap()
}

/// `variants(source, name)`; `Err` where the Python raises.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Ok(vec![]),
    };
    let mut names: Vec<(Text, Option<Caps>)> = vec![];
    for m in finditer(&decl_regex(), &clean, opening + 1, end) {
        let n = group(&clean, &m, 3).to_vec();
        match names.iter_mut().find(|(k, _)| *k == n) {
            Some(entry) => entry.1 = None,
            None => names.push((n, Some(m))),
        }
    }
    let mut changes: Vec<Vec<Edit>> = vec![];
    let mut narrowed: Vec<Text> = vec![];
    for (var, decl) in &names {
        let Some(decl) = decl else { continue };
        let Some((kind, drops)) = narrow(&clean, var, opening, end, decl)? else { continue };
        let register = if st(group(&clean, decl, 2)).contains("register") { "register " } else { "" };
        let mut edits: Vec<Edit> = vec![(decl[4].unwrap(), decl[6].unwrap(), cs(&format!("{register}{kind} ")))];
        edits.extend(drops.iter().map(|&(a, b)| (a, b, vec![])));
        changes.push(edits);
        narrowed.push(var.clone());
    }
    if changes.is_empty() {
        return Ok(vec![]);
    }
    let apply = |edits: &[Edit]| -> Text {
        let mut ordered = edits.to_vec();
        ordered.sort_by(|a, b| b.cmp(a));
        splice(source.to_vec(), &ordered)
    };
    let mut result: Vec<(String, Text)> = vec![];
    for (edits, var) in changes.iter().zip(&narrowed).take(LIMIT - 1) {
        let text = apply(edits);
        if let Some(copied) = without_copies(&text, name, var)? {
            if !copied.is_empty() {
                result.push((FAMILY.to_string(), copied));
            }
        }
        result.push((FAMILY.to_string(), text));
    }
    if changes.len() > 1 {
        let all: Vec<Edit> = changes.iter().flatten().cloned().collect();
        result.push((FAMILY.to_string(), apply(&all)));
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_read_local_narrow.variants" => {
            let r = variants(&text(a[0]), &text(a[1])).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
