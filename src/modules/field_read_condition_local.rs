//! field_read_condition_local.py: a field read in an `if` condition kept in a local that the body of that `if` reuses.
//! `variants(source, name)`; `Err(())` where Python raises (an offset `int(s, 0)` rejects, or a TypeError comparing an
//! offset to an unclosed brace), which `dispatch` hands back as `ni`.
use super::csource::{blank, find};
use super::float_record_copy_repairs::int_auto;
use super::pattern_repairs::{close, finditer, re, slice, splice, Edit};
use super::wave3_m_util::{find_ch, grp, rstrip, lstrip};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "field_read_condition_local";
const LIMIT: usize = 4;
const FIELD: &str = r"\(\(Field_(?P<type>[A-Za-z_]\w*)\s*\*\)\s*\(\(\(char\s*\*\)\s*(?P<base>[A-Za-z_]\w*)\)\s*\+\s*(?P<offset>0[xX][0-9A-Fa-f]+|\d+)\)\)\s*->\s*v\b";

type Key = (Text, Text, i128);
type Hit = Vec<Option<usize>>;

fn key(clean: &[char], hit: &Hit) -> Result<Key, ()> {
    Ok((grp(clean, hit, 1).unwrap().to_vec(), grp(clean, hit, 2).unwrap().to_vec(), int_auto(grp(clean, hit, 3).unwrap())?))
}

fn is_comparison_operand(clean: &[char], start: usize, end: usize, left: usize, right: usize) -> bool {
    let before = rstrip(slice(clean, left, start));
    let after = lstrip(slice(clean, end, right));
    re(r"(?:==|!=|<=|>=|[<>])$").search(before, 0).is_some() || re(r"(?:==|!=|<=|>=|[<>])(?!=)").match_at(after, 0).is_some()
}

fn written(clean: &[char], begin: usize, limit: usize, k: &Key) -> Result<bool, ()> {
    let fld = re(FIELD);
    let after_rx = re(r"\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\s*(?:\+\+|--)");
    let before_rx = re(r"(?:\+\+|--)\s*$");
    for hit in finditer(&fld, clean, begin, limit) {
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        if &key(clean, &hit)? == k && after_rx.match_at(slice(clean, e, e + 6), 0).is_some() {
            return Ok(true);
        }
        if &key(clean, &hit)? == k && before_rx.search(slice(clean, begin.max(s.saturating_sub(4)), s), 0).is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(Text, Text)>, ()> {
    let Some(sp) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return Ok(vec![]) };
    let fld = re(FIELD);
    let mut reads: Vec<(Key, Vec<Hit>)> = vec![];
    for hit in finditer(&fld, &clean, opening, sp.1) {
        let k = key(&clean, &hit)?;
        match reads.iter_mut().find(|(kk, _)| *kk == k) {
            Some((_, v)) => v.push(hit),
            None => reads.push((k, vec![hit])),
        }
    }
    let if_rx = re(r"\bif\s*\(");
    let mut out: Vec<Text> = vec![];
    for (k, hits) in &reads {
        if hits.len() < 2 || written(&clean, opening, sp.1, k)? {
            continue;
        }
        let first = &hits[0];
        let (fs, fe) = (first[0].unwrap(), first[1].unwrap());
        let mut found: Option<(usize, usize)> = None;
        for branch in finditer(&if_rx, &clean, opening, fs) {
            let be = branch[1].unwrap();
            if let Some(stop) = close(&clean, be - 1, '(', ')') {
                if be <= fs && fs < stop {
                    found = Some((be, stop));
                }
            }
        }
        let Some((be, stop)) = found else { continue };
        if !is_comparison_operand(&clean, fs, fe, be, stop - 1) {
            continue;
        }
        let Some(body) = re(r"\s*\{").match_at(slice(&clean, stop, sp.1), 0) else { continue };
        let body_open = stop + body[1].unwrap() - 1;
        let body_stop = close(&clean, body_open, '{', '}');
        let mut inside: Vec<&Hit> = vec![];
        for other in &hits[1..] {
            if body_open < other[0].unwrap() {
                let Some(bs) = body_stop else { return Err(()) };
                if other[1].unwrap() < bs {
                    inside.push(other);
                }
            }
        }
        if body_stop.is_none() || inside.is_empty() {
            continue;
        }
        let local = cs(&format!("{}_field_{:X}", k.1.iter().collect::<String>(), k.2));
        let ls: String = local.iter().collect();
        if re(&format!(r"\b{ls}\b")).search(&clean, 0).is_some() {
            continue;
        }
        let mut wrapped = cs("(");
        wrapped.extend_from_slice(&local);
        wrapped.extend_from_slice(&cs(" = "));
        wrapped.extend_from_slice(&source[fs..fe]);
        wrapped.push(')');
        let mut edits: Vec<Edit> = vec![(fs, fe, wrapped)];
        for o in &inside {
            edits.push((o[0].unwrap(), o[1].unwrap(), local.clone()));
        }
        edits.sort();
        edits.reverse();
        let text = splice(source.to_vec(), &edits);
        let nl = find_ch(source, '\n', opening, source.len()).map_or(0, |p| p + 1);
        let tail = &source[nl..];
        let n = tail.iter().take_while(|&&c| c == ' ' || c == '\t').count();
        let indent: Text = if n > 0 { tail[..n].to_vec() } else { cs("  ") };
        let mut t = text[..nl.min(text.len())].to_vec();
        t.extend_from_slice(&indent);
        t.extend_from_slice(&k.0);
        t.push(' ');
        t.extend_from_slice(&local);
        t.extend_from_slice(&cs(";\n"));
        t.extend_from_slice(&text[nl.min(text.len())..]);
        out.push(t);
    }
    out.truncate(LIMIT);
    Ok(out.into_iter().map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_read_condition_local.variants" => match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => Some(list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
            Err(()) => Some("ni".into()),
        },
        _ => None,
    }
}
