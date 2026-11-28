//! flag_word_bitfield_repairs.py: a flag word read, masked, or-ed and stored back, written as bit-fields.
//! Keep-Python domain: `variants` answers `Err` (the Python raises) for a zero mask, a decimal literal with a leading
//! zero, a literal beyond 128 bits, or a rewrite whose function `view` vanishes.
use super::csource::find;
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, int0, span, strip};
use super::{cs, escape};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "flag_word_bitfield";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const WORD_TYPES: &str = r"(?:u32|s32|unsigned\s+int|unsigned|int|u_int)";

fn num(t: &[char]) -> R<u128> {
    int0(t)?.ok_or(())
}

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_edit(source, edits)`: applied last-first.
fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut ed = edits.to_vec();
    ed.sort();
    let mut text = source.to_vec();
    for (a, b, t) in ed.iter().rev() {
        let mut out = text[..*a].to_vec();
        out.extend_from_slice(t);
        out.extend_from_slice(&text[(*b).min(text.len())..]);
        text = out;
    }
    text
}

/// `_bits(mask)`: `(low, width)` of a single run of ones; `Err` for a zero mask (Python's negative shift).
fn bits(mask: u128) -> R<Option<(u32, u32)>> {
    if mask == 0 {
        return Err(());
    }
    let low = mask.trailing_zeros();
    let run = mask >> low;
    Ok(if run & (run + 1) == 0 { Some((low, 128 - run.leading_zeros())) } else { None })
}

struct Update {
    start: usize,
    end: usize,
    ptr: Text,
    field: Text,
    src: Text,
    low: u32,
    width: u32,
    value: u128,
}

fn update(clean: &[char]) -> R<Option<Update>> {
    let p = re(&format!(r"(?P<ptr>\w+)->(?P<f>\w+)\s*=\s*\(\s*(?P<src>\w+(?:->\w+)?)\s*&\s*(?P<inv>~)?\s*(?P<mask>{NUM})u?\s*\)\s*\|\s*(?P<val>{NUM})u?\s*;"));
    for h in p.find_all(clean) {
        let m = num(grp(clean, &h, 5).unwrap())? & 0xFFFF_FFFF;
        let mask = if grp(clean, &h, 4).is_some() { m } else { !m & 0xFFFF_FFFF };
        let value = num(grp(clean, &h, 6).unwrap())?;
        let Some((low, width)) = bits(mask)? else { continue };
        let (ptr, field, src) = (grp(clean, &h, 1).unwrap(), grp(clean, &h, 2).unwrap(), grp(clean, &h, 3).unwrap());
        let mut full: Text = ptr.to_vec();
        full.extend("->".chars());
        full.extend_from_slice(field);
        let first_word: Option<Text> = re(r"\w+").find_all(src).first().map(|x| src[x[0].unwrap()..x[1].unwrap()].to_vec());
        let ok_src = src == &full[..] || first_word.as_deref() == Some(src);
        if value & !mask != 0 || mask & 0xFF00_0000 == 0xFF00_0000 || !ok_src {
            continue;
        }
        let (s, en) = span(&h, 0);
        return Ok(Some(Update { start: s, end: en, ptr: ptr.to_vec(), field: field.to_vec(), src: src.to_vec(), low, width, value }));
    }
    Ok(None)
}

/// `_hoist(source, name, ptr)`.
fn hoist(source: &[char], name: &[char], ptr: &[char]) -> R<Option<Text>> {
    let part = view(source, name).ok_or(())?;
    let mut rows: Vec<(usize, usize, Text)> = vec![];
    let mut pos = part.opening;
    for line in slice(source, part.opening, part.end).split(|&c| c == '\n') {
        rows.push((pos, pos + line.len() + 1, line.to_vec()));
        pos += line.len() + 1;
    }
    let store = re(&format!(r"^([ \t]*){}->(\w+)\s*=\s*(.+);$", e(ptr)));
    let numre = cs(NUM);
    let mut first: Option<(usize, Text)> = None;
    for (index, (start, end, text)) in rows.iter().enumerate() {
        let Some(h) = store.match_at(text, 0) else { continue };
        if text.iter().filter(|&&c| c == '=').count() != 1 {
            continue;
        }
        let literal = fullmatch(&[&numre], 0, strip(grp(text, &h, 3).unwrap())).is_some();
        let indent = grp(text, &h, 1).unwrap().to_vec();
        match &first {
            None => {
                if literal {
                    return Ok(None);
                }
                first = Some((index, indent));
            }
            Some((fi, find_)) => {
                if literal && &indent == find_ {
                    let moved = slice(source, *start, *end).to_vec();
                    return Ok(Some(apply(source, &[(*start, *end, vec![]), (rows[*fi].0, rows[*fi].0, moved)])));
                }
            }
        }
    }
    Ok(None)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let body = slice(&part.clean, part.opening, part.end);
    let Some(u) = update(body)? else { return Ok(vec![]) };
    let base = part.opening;
    let (ptr, field) = (&u.ptr, &u.field);
    let mem_re = re_m(&format!(r"^([ \t]*){WORD_TYPES}[ \t]+{}[ \t]*;[ \t]*$", e(field)));
    let prefix = slice(&part.clean, 0, part.opening);
    let members = mem_re.find_all(prefix);
    if members.len() != 1 {
        return Ok(vec![]);
    }
    let member = &members[0];
    let (ms, me) = span(member, 0);
    let byte = re(&format!(r"\*\s*\(\s*(?:volatile\s+)?u8\s*\*\s*\)\s*&\s*{}->{}\s*=\s*([^;]+);", e(ptr), e(field))).search(body, 0);
    let top: i64 = if byte.is_some() { 8 } else { 0 };
    let middle = 32 - top - u.width as i64 - u.low as i64;
    if middle < 0 {
        return Ok(vec![]);
    }
    let fs: String = field.iter().collect();
    let ps: String = ptr.iter().collect();
    let parts = [(format!("{fs}_byte"), top), (format!("{fs}_mid"), middle), (format!("{fs}_set"), u.width as i64), (format!("{fs}_low"), u.low as i64)];
    let mut members_text: Text = grp(prefix, member, 1).unwrap().to_vec();
    members_text.extend(cs(&parts.iter().filter(|(_, w)| *w != 0).map(|(n, w)| format!("u32 {n}:{w};")).collect::<Vec<_>>().join(" ")));
    let mut edits: Vec<(usize, usize, Text)> = vec![
        (ms, me, members_text),
        (base + u.start, base + u.end, cs(&format!("{ps}->{fs}_set = {};", u.value >> u.low))),
    ];
    if let Some(b) = &byte {
        let (bs, be) = span(b, 0);
        let (g1s, g1e) = span(b, 1);
        let value_text: String = strip(slice(source, base + g1s, base + g1e)).iter().collect();
        edits.push((base + bs, base + be, cs(&format!("{ps}->{fs}_byte = {value_text};"))));
    }
    let mut full: Text = ptr.clone();
    full.extend("->".chars());
    full.extend_from_slice(field);
    if u.src != full {
        let se = e(&u.src);
        let read = re_m(&format!(r"^[ \t]*{se}\s*=\s*{}->{}\s*;[ \t]*\n", e(ptr), e(field))).search(body, 0);
        let declared = re_m(&format!(r"^[ \t]*{WORD_TYPES}[ \t]+{se}[ \t]*;[ \t]*\n")).search(body, 0);
        let uses = re(&format!(r"(?<![>\w]){se}\b")).find_all(body).len();
        let Some(read) = read else { return Ok(vec![]) };
        if uses != 2 + declared.is_some() as usize {
            return Ok(vec![]);
        }
        let (rs, re_) = span(&read, 0);
        edits.push((base + rs, base + re_, vec![]));
        if let Some(d) = declared {
            let (ds, de) = span(&d, 0);
            edits.push((base + ds, base + de, vec![]));
        }
    }
    let plain = apply(source, &edits);
    let mut out = vec![plain.clone()];
    let vol = re(&format!(r"volatile\s+((?:struct\s+)?\w+\s*\*\s*{}\s*;)", e(ptr)));
    let dropped = match vol.find_all(&plain).first() {
        Some(m) => {
            let (s, en) = span(m, 0);
            let (gs, ge) = span(m, 1);
            let mut d = plain[..s].to_vec();
            d.extend_from_slice(&plain[gs..ge]);
            d.extend_from_slice(&plain[en..]);
            d
        }
        None => plain.clone(),
    };
    if dropped != plain {
        out.push(dropped);
    }
    for variant in out.clone() {
        if let Some(moved) = hoist(&variant, name, ptr)? {
            out.push(moved);
        }
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    let _ = (slice_from, finditer);
    Ok(seen.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "flag_word_bitfield_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}
