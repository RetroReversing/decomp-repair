//! stored_member_readback.py: a narrow member the function has just stored, read back instead of the local's mask or cast.
//! Complete; `Err` (answered `ni`) only where the Python raises (an oversized offset in `_field`, brace pairs the kernel refuses).
use super::arm_block_support::{statements, NUMBER};
use super::fence_regroup::fences;
use super::field_copy_reread::{field, may_touch};
use super::hand_found_support::{blocks, calls_in, local_type, simple, store_target, writes};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, re};
use super::wave3_m_util::{grp, strip};
use super::{cs, escape, rx};
use crate::pyre::Regex;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "stored_member_readback";
const UNFENCED: &str = "stored_member_readback_unfenced";
const MAX_CHILDREN: usize = 8;
const WINDOW: usize = 12;

fn width_of(kind: &[char]) -> (i128, bool) {
    match kind.iter().collect::<String>().as_str() {
        "s8" => (1, true),
        "u8" => (1, false),
        "s16" => (2, true),
        _ => (2, false),
    }
}
fn spelled_kind(size: i128, signed: bool) -> Text {
    cs(match (size, signed) {
        (1, true) => "s8",
        (1, false) => "u8",
        (2, true) => "s16",
        _ => "u16",
    })
}
fn full(p: &str) -> Regex {
    rx(&[&cs("(?:"), &cs(p), &cs(r")\Z")], 0)
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn is_ident(t: &[char]) -> bool {
    full(IDENT).match_at(t, 0).is_some()
}
fn whole_paren(t: &[char]) -> bool {
    t.first() == Some(&'(') && close(t, 0, '(', ')') == Some(t.len())
}

/// `_member(text)`: (kind, start of the kind, end of it).
fn member(text: &[char]) -> Option<(Text, usize, usize)> {
    let fs = full(&format!(r"M2C_FIELD\s*\(\s*{IDENT}\s*,\s*(?P<kind>[su](?:8|16))\s*\*\s*,\s*{NUMBER}\s*\)"));
    if let Some(m) = fs.match_at(text, 0) {
        let k = fs.names["kind"];
        return Some((grp(text, &m, k).unwrap().to_vec(), m[2 * k].unwrap(), m[2 * k + 1].unwrap()));
    }
    let cs_ = re(r"\(?\s*\*\s*(?P<wrap>\(\s*)?\(\s*(?:volatile\s+)?(?P<kind>[su](?:8|16))\s*\*\s*\)");
    let m = cs_.match_at(text, 0)?;
    let end = m[1].unwrap();
    if re(r"\[|->").search(&text[end..], 0).is_some() {
        return None;
    }
    let mut rest = strip(&text[end..]).to_vec();
    let wrap = m[cs_.names["wrap"] * 2].is_some();
    for _ in 0..(text.first() == Some(&'(')) as usize + wrap as usize {
        if rest.last() != Some(&')') {
            return None;
        }
        rest.pop();
        rest = strip(&rest).to_vec();
    }
    if !is_ident(&rest) && (rest.first() != Some(&'(') || close(&rest, 0, '(', ')') != Some(rest.len())) {
        return None;
    }
    let k = cs_.names["kind"];
    Some((grp(text, &m, k).unwrap().to_vec(), m[2 * k].unwrap(), m[2 * k + 1].unwrap()))
}

fn read(lvalue: &[char], mem: &(Text, usize, usize), size: i128, signed: bool) -> Text {
    let (kind, start, end) = mem;
    let wanted = if width_of(kind) == (size, signed) { kind.clone() } else { spelled_kind(size, signed) };
    let mut text = lvalue[..*start].to_vec();
    text.extend(wanted);
    text.extend_from_slice(&lvalue[*end..]);
    if whole_paren(&text) {
        text
    } else {
        let mut o = vec!['('];
        o.extend(text);
        o.push(')');
        o
    }
}

fn stored_local(value: &[char], size: i128) -> Option<Text> {
    if is_ident(value) {
        return Some(value.to_vec());
    }
    let f = full(&format!(r"\(\s*(?P<kind>[su](?:8|16))\s*\)\s*(?P<local>{IDENT})"));
    let m = f.match_at(value, 0)?;
    (width_of(grp(value, &m, f.names["kind"]).unwrap()).0 == size).then(|| grp(value, &m, f.names["local"]).unwrap().to_vec())
}

fn other_member(target: &[char], lvalue: &[char]) -> R<bool> {
    let (stored, other) = (field(lvalue)?, field(target)?);
    Ok(match (stored, other) {
        (Some(s), Some(o)) => !may_touch(&o, &s),
        _ => false,
    })
}

type Piece = (usize, usize, Text);

fn reads_of(clean: &[char], lo: usize, hi: usize, local: &[char], same_type: bool, lvalue: &[char], mem: &(Text, usize, usize)) -> Vec<Piece> {
    let n = esc(local);
    let (size, signed) = width_of(&mem.0);
    let mask = if size == 2 { "0[xX]0*[fF]{4}|65535" } else { "0[xX]0*[fF]{2}|255" };
    let casts: [(&str, i128, bool); 8] = [("u16", 2, false), ("unsigned short", 2, false), ("s16", 2, true), ("short", 2, true), ("u8", 1, false), ("unsigned char", 1, false), ("s8", 1, true), ("signed char", 1, true)];
    let text = &clean[lo..hi];
    let mut found: Vec<Piece> = vec![];
    let r1 = re(&format!(r"\(\s*(?P<read>{n}\s*&\s*(?:{mask}))\s*\)"));
    for m in r1.find_all(text) {
        let k = r1.names["read"];
        found.push((lo + m[2 * k].unwrap(), lo + m[2 * k + 1].unwrap(), read(lvalue, mem, size, false)));
    }
    let alt: Vec<&str> = casts.iter().map(|c| c.0).collect();
    let r2 = re(&format!(r"\(\s*(?P<kind>{})\s*\)\s*{n}\b(?!\s*(?:\[|\.|->|\())", alt.join("|")));
    for m in r2.find_all(text) {
        let kind: String = grp(text, &m, r2.names["kind"]).unwrap().iter().collect();
        let c = casts.iter().find(|c| c.0 == kind).unwrap();
        if c.1 == size {
            found.push((lo + m[0].unwrap(), lo + m[1].unwrap(), read(lvalue, mem, c.1, c.2)));
        }
    }
    if same_type {
        let r3 = re(&format!(r"(?<![\w.>&]){n}\b(?!\s*(?:\[|\.|->|\(|\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=)))"));
        for m in r3.find_all(text) {
            let at = lo + m[0].unwrap();
            if !found.iter().any(|(a, b, _)| *a <= at && at < *b) {
                found.push((at, at + local.len(), read(lvalue, mem, size, signed)));
            }
        }
    }
    found.sort();
    found
}

pub fn readbacks(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let allow = vec![cs("M2C_FIELD"), cs("sizeof")];
    let step = re(r"\+\+|--");
    let head_re = re(r"\s*if\s*\(");
    let compound = re(&format!(r"\s*({IDENT})\s*(?:[-+*/%&|^]|<<|>>)="));
    let mut out = vec![];
    for (lo, hi) in blocks(&part).ok_or(())? {
        let spans = statements(clean, lo as isize, hi as isize).ok_or(())?;
        for (k, &(start, end)) in spans.iter().enumerate() {
            if !simple(&clean[start..end]) {
                continue;
            }
            let Some((lvalue, value)) = store_target(&clean[start..end]) else { continue };
            if !calls_in(&lvalue, &allow).is_empty() {
                continue;
            }
            let Some(mem) = member(&lvalue) else { continue };
            let Some(local) = stored_local(&value, width_of(&mem.0).0) else { continue };
            let Some(kind) = local_type(&part, &local).filter(|k| !k.is_empty()) else { continue };
            let names: Vec<Text> = re(IDENT).find_all(&lvalue).iter().map(|m| lvalue[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
            let mut found: Vec<Vec<Piece>> = vec![];
            for &(a, b) in spans.iter().skip(k + 1).take(WINDOW) {
                let text = &clean[a..b];
                if let Some(head) = head_re.match_at(text, 0) {
                    let open = a + head[1].unwrap() - 1;
                    if let Some(stop) = close(clean, open, '(', ')').filter(|&s| s != 0) {
                        if calls_in(&clean[a + head[1].unwrap()..stop - 1], &allow).is_empty() {
                            let reads = reads_of(clean, open, stop, &local, kind == mem.0, &lvalue, &mem);
                            if !reads.is_empty() {
                                found.push(reads);
                            }
                        }
                    }
                    break;
                }
                if !simple(text) || !calls_in(text, &allow).is_empty() || step.search(text, 0).is_some() {
                    break;
                }
                let assigned = store_target(text);
                let mut target: Option<Text> = assigned.as_ref().map(|x| x.0.clone());
                if target.is_none() {
                    target = compound.match_at(text, 0).map(|m| grp(text, &m, 1).unwrap().to_vec());
                }
                let Some(target) = target else { break };
                let elsewhere = assigned.is_some() && other_member(&target, &lvalue)?;
                if !elsewhere && (!is_ident(&target) || local_type(&part, &target).is_none_or(|t| t.is_empty())) {
                    break;
                }
                let value_at = a + text.iter().position(|&c| c == '=').unwrap() + 1;
                let reads = reads_of(clean, value_at, b, &local, kind == mem.0, &lvalue, &mem);
                if !reads.is_empty() {
                    found.push(reads);
                }
                if names.contains(&target) || writes(text, &local) {
                    break;
                }
            }
            if found.is_empty() {
                continue;
            }
            let sp = &source[start..end];
            let first = strip(sp).first().copied().unwrap();
            let rest = &sp[sp.iter().position(|&c| c == first).unwrap()..];
            let eq = rest.iter().position(|&c| c == '=').unwrap_or(rest.len());
            if strip(&rest[..eq]) != strip(&lvalue) {
                continue;
            }
            if found.len() > 1 {
                let all: Vec<Piece> = found.iter().flatten().cloned().collect();
                out.push(edit(source, &all));
            }
            for reads in &found {
                out.push(edit(source, reads));
            }
        }
    }
    Ok(out)
}

pub fn unfence(source: &[char], name: &[char]) -> Option<Text> {
    let mut text = source.to_vec();
    for _ in 0..64 {
        let fs = match view(&text, name) {
            Some(p) => fences(&p),
            None => vec![],
        };
        let Some(&(start, brace, end, stop)) = fs.first() else { break };
        let mut t = text[..start].to_vec();
        t.extend_from_slice(&text[brace..end]);
        t.extend_from_slice(&text[stop..]);
        text = t;
    }
    (text != source).then_some(text)
}

/// `variants(source, name)`: `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let mut out: Vec<(String, Text)> = readbacks(source, name)?.into_iter().take(MAX_CHILDREN).map(|c| (FAMILY.to_string(), c)).collect();
    if let Some(opened) = unfence(source, name) {
        out.extend(readbacks(&opened, name)?.into_iter().take(MAX_CHILDREN).map(|c| (UNFENCED.to_string(), c)));
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for x in out {
        if !seen.contains(&x) {
            seen.push(x);
        }
    }
    Ok(seen)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_member_readback.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))),
        _ => None,
    }
}
