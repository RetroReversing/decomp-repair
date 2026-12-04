//! late_store_increment.py: an increment m2c held in a local and stored later, written as `+=` where it was computed.
//! Complete; `Err` (answered `ni`) where a sibling raises in Python (an oversized number, brace pairs the kernel refuses).
use super::arm_block_support::{statements, NUMBER};
use super::hand_found_support::{blocks, calls_in, local_type, simple, store_target};
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, View, IDENT};
use super::pattern_repairs::{close, re, re_m, Edit};
use super::stored_compare_readback::{apart, field, Field};
use super::stored_member_readback::readbacks;
use super::wave3_m_util::{fullmatch, grp, lstrip, rstrip, strip};
use super::{cs, escape};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "late_store_increment_reread";
const FAMILY_READBACK: &str = "late_store_increment_readback";
const MAX_CHILDREN: usize = 8;
const WINDOW: usize = 20;
const TYPE: &str = r"[A-Za-z_][\w ]*?(?:\s*\*+)?";

const WORDS: [&str; 8] = ["s32", "u32", "int", "long", "unsigned", "unsigned int", "signed int", "M2C_UNK"];
const TYPES: [&str; 15] = ["s8", "u8", "s16", "u16", "s32", "u32", "f32", "char", "short", "int", "long", "signed", "unsigned", "float", "void"];

fn g(t: &[char]) -> String {
    t.iter().collect()
}

fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

fn is_word(t: &[char]) -> bool {
    WORDS.iter().any(|w| t == &cs(w)[..])
}

fn is_type(t: &[char]) -> bool {
    TYPES.iter().any(|w| t == &cs(w)[..])
}

fn has_type(part: &View, name: &[char]) -> bool {
    local_type(part, name).is_some_and(|t| !t.is_empty())
}

fn fld(part: &View, text: &[char]) -> R<Option<Field>> {
    field(&part.clean, part.opening, text)
}

/// `_only_apart`.
fn only_apart(part: &View, text: &[char], stored: &Field) -> R<bool> {
    let mut text = text.to_vec();
    let cast = re(&format!(
        r"\*\s*\(\s*(?P<kind>{TYPE})\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char|signed char|unsigned char)\s*\*\s*\)\s*(?:\(\s*(?P<wrapped>{IDENT})\s*\)|(?P<base>{IDENT}))\s*\+\s*(?P<offset>{NUMBER})\s*\)"
    ));
    let mac = re(&format!(r"M2C_FIELD\s*\(\s*(?P<base>{IDENT})\s*,\s*(?P<kind>{TYPE})\s*\*\s*,\s*(?P<offset>{NUMBER})\s*\)"));
    let arrow = re(&format!(r"(?<![\w.>]){IDENT}\s*->\s*{IDENT}"));
    for pattern in [&cast, &mac, &arrow] {
        let hits = pattern.find_all(&text);
        for hit in hits.iter().rev() {
            let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
            let f = fld(part, &text[s..e])?;
            if !apart(stored, &f) {
                return Ok(false);
            }
            let mut t = text[..s].to_vec();
            t.extend(cs(" 0 "));
            t.extend_from_slice(&text[e..]);
            text = t;
        }
    }
    if re(r"->|\[|\.\s*[A-Za-z_]|M2C_FIELD|&(?!&)\s*[A-Za-z_]\w*\s*[,);]").search(&text, 0).is_some() {
        return Ok(false);
    }
    if re(r"(?:^|[=(,+\-*/%&|^<>!~?:])\s*\*").search(strip(&text), 0).is_some() {
        return Ok(false);
    }
    Ok(re(r"(?<![\w.])[A-Za-z_]\w*").find_all(&text).iter().all(|m| {
        let n = &text[m[0].unwrap()..m[1].unwrap()];
        is_type(n) || has_type(part, n)
    }))
}

/// `_plain`.
fn plain(part: &View, text: &[char], stored: &Field, local: &[char]) -> R<bool> {
    if !simple(text) || !calls(text).is_empty() || re(r"\+\+|--").search(text, 0).is_some() {
        return Ok(false);
    }
    let compound = re(r"\s*([^;=]+?)\s*(?:<<|>>|[-+*/%&|^])=(?!=)").match_at(text, 0);
    let target: Text = match &compound {
        Some(c) => strip(grp(text, c, 1).unwrap()).to_vec(),
        None => match store_target(text) {
            Some(h) => strip(&h.0).to_vec(),
            None => return Ok(false),
        },
    };
    if fullmatch(&[&cs(IDENT)], 0, &target).is_some() {
        return Ok(target != local && target != stored.0 && has_type(part, &target));
    }
    Ok(apart(stored, &fld(part, &target)?))
}

type Site = (Vec<Edit>, bool);

/// `_site`.
fn site(part: &View, source: &[char], decl: &Decl) -> R<Option<Site>> {
    let local = decl.name(part);
    let clean = &part.clean;
    let kind: Text = decl.type_(part).split(|&c| crate::scan::py_isspace(c)).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(&' ');
    if !is_word(&kind) {
        return Ok(None);
    }
    let mentions = refs(part, decl);
    if mentions.len() < 3 {
        return Ok(None);
    }
    let first = mentions[0].0;
    let mut found: Option<(usize, Vec<(usize, usize)>)> = None;
    for (lo, hi) in blocks(part).ok_or(())? {
        let spans = statements(clean, lo as isize, hi as isize).ok_or(())?;
        if let Some(k) = spans.iter().position(|&(a, b)| a <= first && first < b && strip(&clean[a..first]).is_empty()) {
            found = Some((k, spans));
            break;
        }
    }
    let Some((k, spans)) = found else { return Ok(None) };
    let (start, end) = spans[k];
    let pat = cs(&format!(r"\s*{}\s*=\s*([^;=]+?)\s*([-+])\s*({NUMBER})\s*;\s*", g(local)));
    let Some(total) = fullmatch(&[&pat], 0, &clean[start..end]) else { return Ok(None) };
    let stmt = &clean[start..end];
    let place_raw = grp(stmt, &total, 1).unwrap();
    if !calls(place_raw).is_empty() {
        return Ok(None);
    }
    let place = strip(place_raw);
    let Some(stored) = fld(part, place)? else { return Ok(None) };
    match &stored.1 {
        Some(t) if is_word(t) => {}
        _ => return Ok(None),
    }
    if stored.0 == local {
        return Ok(None);
    }
    let last = mentions[mentions.len() - 1].0;
    let mut store: Option<usize> = None;
    let mut broke = false;
    for j in (k + 1)..spans.len().min(k + 1 + WINDOW) {
        let (a, b) = spans[j];
        let text = &clean[a..b];
        let hit = if simple(text) { store_target(text) } else { None };
        if store.is_none() {
            if let Some(h) = &hit {
                if h.1 == local && squash(&h.0) == squash(place) {
                    store = Some(j);
                    if b > last {
                        return Ok(None);
                    }
                    continue;
                }
            }
            let lre = re(&g(&escape(local)));
            let mut replaced: Text = vec![];
            let mut pos = 0;
            for m in lre.find_all(text) {
                replaced.extend_from_slice(&text[pos..m[0].unwrap()]);
                replaced.push('0');
                pos = m[1].unwrap();
            }
            replaced.extend_from_slice(&text[pos..]);
            if !plain(part, text, &stored, local)? || !only_apart(part, &replaced, &stored)? {
                return Ok(None);
            }
            continue;
        }
        if a <= last && last < b {
            if let Some(head) = re(r"\s*if\s*\(").match_at(text, 0) {
                let Some(stop) = close(clean, a + head[1].unwrap() - 1, '(', ')') else { return Ok(None) };
                if last >= stop
                    || !calls(&clean[a + head[1].unwrap()..stop - 1]).is_empty()
                    || re(r"\+\+|--").search(&clean[a..stop], 0).is_some()
                {
                    return Ok(None);
                }
            } else if !plain(part, text, &stored, local)? {
                return Ok(None);
            }
            broke = true;
            break;
        }
        if !plain(part, text, &stored, local)? {
            return Ok(None);
        }
    }
    if !broke {
        return Ok(None);
    }
    let Some(store) = store else { return Ok(None) };
    if strip(&clean[spans[store].0..spans[store].1]).is_empty() {
        return Ok(None);
    }
    let (mut a, b) = spans[store];
    a += (b - a) - lstrip(&clean[a..b]).len();
    let (ps, pe) = (start + total[2].unwrap(), start + total[3].unwrap());
    let written = strip(&source[ps..pe]).to_vec();
    let op = grp(stmt, &total, 2).unwrap();
    let step = grp(stmt, &total, 3).unwrap();
    let head_len = rstrip(&clean[start..end]).len();
    let mut replacement = written.clone();
    replacement.push(' ');
    replacement.extend_from_slice(op);
    replacement.extend(cs("= "));
    replacement.extend_from_slice(step);
    replacement.push(';');
    let mut edits: Vec<Edit> = vec![(first, start + head_len, replacement)];
    let line_start = source[..a].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let line_end = source[b.saturating_sub(1)..].iter().position(|&c| c == '\n').map(|p| b.saturating_sub(1) + p);
    let after_semi = |from: usize, to: usize| -> bool {
        let seg = &source[from..to];
        let tail = match seg.iter().position(|&c| c == ';') {
            Some(p) => &seg[p + 1..],
            None => &seg[0..0],
        };
        strip(tail).is_empty()
    };
    match line_end {
        Some(le) if strip(&source[line_start..a]).is_empty() && after_semi(a, le) => edits.push((line_start, le + 1, vec![])),
        _ => {
            let semi = clean[a..b].iter().position(|&c| c == ';').ok_or(())?;
            edits.push((a, a + semi + 1, vec![]));
        }
    }
    let read: Text = if written.first() == Some(&'*') {
        let mut r = vec!['('];
        r.extend_from_slice(&written);
        r.push(')');
        r
    } else {
        written.clone()
    };
    for &(s, e) in &mentions[1..] {
        if !(a <= s && s < b) {
            edits.push((s, e, read.clone()));
        }
    }
    let dre = re_m(&format!(r"^[ \t]*{}\s*{}\s*;[ \t]*\n", g(&escape(decl.type_(part))), g(local)));
    if let Some(d) = dre.search(source, part.opening) {
        if d[0].unwrap() <= decl.start && decl.start < d[1].unwrap() {
            edits.push((d[0].unwrap(), d[1].unwrap(), vec![]));
        }
    }
    Ok(Some((edits, store > k + 1)))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:volatile|union|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return Ok(vec![]);
    }
    let mut sites: Vec<(Text, Site)> = vec![];
    for decl in locals_for(&part) {
        let n = decl.name(&part).to_vec();
        if sites.iter().any(|(k, _)| *k == n) {
            continue;
        }
        if let Some(found) = site(&part, source, &decl)? {
            sites.push((n, found));
        }
    }
    if sites.is_empty() {
        return Ok(vec![]);
    }
    let (mut child, mut names, mut away_any) = (source.to_vec(), 0usize, false);
    for (local, _) in &sites {
        let part = view(&child, name).ok_or(())?;
        let decl = locals_for(&part).into_iter().find(|d| d.name(&part) == &local[..]);
        let found = match decl {
            Some(d) => site(&part, &child, &d)?,
            None => None,
        };
        if let Some((edits, away)) = found {
            child = edit(&child, &edits);
            names += 1;
            away_any = away_any || away;
        }
    }
    let mut children: Vec<(Text, bool)> = if names > 0 { vec![(child, away_any)] } else { vec![] };
    if sites.len() > 1 {
        for (_, (edits, away)) in &sites {
            children.push((edit(source, edits), *away));
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (text, away) in children {
        let mut again = readbacks(&text, name)?;
        again.sort_by_key(|c| c.iter().filter(|&&x| x == '&').count() + c.windows(2).filter(|w| w == &['(', 'u']).count());
        for other in again.into_iter().take(2) {
            out.push((FAMILY_READBACK.to_string(), other));
        }
        if away {
            out.push((FAMILY.to_string(), text));
        }
    }
    let mut res: Vec<(String, Text)> = vec![];
    for x in out {
        if !res.contains(&x) {
            res.push(x);
        }
    }
    res.truncate(MAX_CHILDREN);
    Ok(res)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "late_store_increment.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))),
        _ => None,
    }
}

/// `calls_in(text)` with its default `allow=('M2C_FIELD', 'sizeof')`.
fn calls(text: &[char]) -> Vec<Text> {
    calls_in(text, &[cs("M2C_FIELD"), cs("sizeof")])
}
