//! frame_slot_alias_split.py: frame-struct members read as plain scalars and pointer stores written as record members.
//! `None` (`ni`): a decimal offset with leading zeros (Python's `int(x, 0)` raises) or a number beyond 128 bits.
use super::default_alias_label_reset::int0;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, py_int, re, rstrip, slice, span};
use super::wave3_m_util::{fullmatch, grp};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "frame_slot_alias_split";

pub fn size_of(t: &[char]) -> Option<i128> {
    let t: String = t.iter().collect();
    Some(match t.as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => 1,
        "s16" | "u16" | "short" | "unsigned short" => 2,
        "s32" | "u32" | "int" | "unsigned" | "unsigned int" | "f32" | "float" => 4,
        _ => return None,
    })
}

fn split_ws(t: &[char]) -> Vec<&[char]> {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect()
}

pub fn join_ws(t: &[char]) -> Text {
    let mut out = vec![];
    for w in split_ws(t) { if !out.is_empty() { out.push(' '); } out.extend_from_slice(w); }
    out
}

/// `_members(body)`: `{member: (type, offset)}` as a list; outer `None`: Python raises/hands over; inner `None`: not plain.
pub fn members(body: &[char]) -> Option<Option<Vec<(Text, (Text, i128))>>> {
    let mut found: Vec<(Text, (Text, i128))> = vec![];
    let mut at: i128 = 0;
    let decl = re(&format!(r"((?:unsigned\s+|signed\s+)?{IDENT}(?:\s+int)?)\s+(.+)$"));
    let piece_re = format!(r"\s*({IDENT})\s*(?:\[\s*(\d+)\s*\])?\s*");
    for declaration in body.split(|&c| c == ';') {
        let text = join_ws(declaration);
        if text.is_empty() { continue; }
        let Some(m) = decl.match_at(&text, 0) else { return Some(None) };
        let ty = grp(&text, &m, 1).unwrap();
        let Some(size) = size_of(ty) else { return Some(None) };
        let names = grp(&text, &m, 2).unwrap();
        for piece in names.split(|&c| c == ',') {
            let Some(n) = fullmatch(&[&cs(&piece_re)], 0, piece) else { return Some(None) };
            at = -((-at).div_euclid(size)) * size;
            let nm = grp(piece, &n, 1).unwrap().to_vec();
            let entry = (ty.to_vec(), at);
            if let Some(e) = found.iter_mut().find(|e| e.0 == nm) { e.1 = entry; } else { found.push((nm, entry)); }
            let count = match grp(piece, &n, 2) { Some(d) => py_int(d, 10)?, None => 1 };
            at += size * count;
        }
    }
    Some(Some(found))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let frame_re = re(&format!(r"struct\s*\{{([^{{}}]*)\}}\s*({IDENT})\s*;"));
    let Some(frame) = frame_re.search(&clean[..part.end.min(clean.len())], part.opening) else { return Some(vec![]) };
    let (fs, fe) = span(&frame, 0);
    let _ = fs;
    let var = grp(clean, &frame, 2).unwrap().to_vec();
    let mem = match members(grp(clean, &frame, 1).unwrap())? {
        Some(m) if !m.is_empty() => m,
        _ => return Some(vec![]),
    };
    let var_s: String = var.iter().collect();
    let mut changes: Vec<(usize, usize, Text)> = vec![];
    let mut records: Vec<(Text, Text)> = vec![];
    let region = slice(clean, fe, part.end);
    let use_re = re(&format!(r"(?<![&\w.>])({})\.({IDENT})\b", super::escape(&var).iter().collect::<String>()));
    let assign = re(r"\s*(?:[-+|&^*/%]|<<|>>)?=(?!=)|\s*(?:\+\+|--)");
    for hit in finditer(&use_re, region, 0, region.len()) {
        let (hs, he) = span(&hit, 0);
        let start = fe + hs;
        let member = grp(region, &hit, 2).unwrap();
        let entry = mem.iter().find(|e| e.0 == member).map(|e| e.1.clone());
        let after = slice(clean, fe + he, part.end);
        let Some((kind, offset)) = entry else { continue };
        if size_of(&kind) == Some(1) || assign.match_at(after, 0).is_some() { continue; }
        let before = rstrip(&clean[..start]);
        if before.ends_with(&['+', '+']) || before.ends_with(&['-', '-']) { continue; }
        let k: String = kind.iter().collect();
        changes.push((start, fe + he, cs(&format!("(*({k} *)((char *)&{var_s} + {offset}))"))));
    }
    let reads = changes.len();
    let store = re(&format!(r"\*\(\(((?:unsigned\s+)?{IDENT})\s*\*\)\s*\(\(\(char\s*\*\)\s*({IDENT})\)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\)\)(\s*(?:[-+|&^]|<<|>>)?=(?!=))"));
    for hit in finditer(&store, clean, fe, part.end) {
        let kind = grp(clean, &hit, 1).unwrap();
        let pointer = grp(clean, &hit, 2).unwrap();
        let offset = int0(grp(clean, &hit, 3).unwrap())?;
        let size = size_of(kind);
        let Some(size) = size else { continue };
        if size == 1 || offset % size != 0 || pointer == var { continue; }
        let k: String = kind.iter().collect();
        let record = cs(&format!("__repair_rec_{offset}_{}", k.replace(' ', "_")));
        let rs: String = record.iter().collect();
        let text = cs(&format!("typedef struct {{ char pad[{offset}]; {k} f; }} {rs};\n"));
        if let Some(e) = records.iter_mut().find(|e| e.0 == record) { e.1 = text; } else { records.push((record.clone(), text)); }
        let mut rep: Text = cs("((");
        rep.extend_from_slice(&record);
        rep.extend(cs(" *) "));
        rep.extend_from_slice(pointer);
        rep.extend(cs(")->f"));
        rep.extend_from_slice(grp(clean, &hit, 4).unwrap());
        let (a, b) = span(&hit, 0);
        changes.push((a, b, rep));
    }
    if reads == 0 || changes.len() == reads { return Some(vec![]); }
    let head = &part.source[..part.opening];
    let at = (0..head.len()).rev().find(|&i| head[i..].starts_with(name))?;
    let start = head[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let mut typedefs: Text = vec![];
    for (record, text) in &records {
        let mut needle = cs("} ");
        needle.extend_from_slice(record);
        needle.push(';');
        if !source.windows(needle.len()).any(|w| w == &needle[..]) { typedefs.extend_from_slice(text); }
    }
    changes.push((start, start, typedefs));
    Some(vec![(cs(FAMILY), edit(source, &changes))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_slot_alias_split.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
