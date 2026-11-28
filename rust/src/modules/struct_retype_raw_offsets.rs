//! struct_retype_raw_offsets.py: raw `M2C_FIELD(p, T *, off)` accesses of one pointer retyped as the members of one struct.
//! Complete for every argument except an offset literal `int(text, 0)` rejects (a decimal with a leading zero) or one too
//! large for an `i128`: `variants` answers `None` there and dispatch hands back (`ni`).
use super::csource::{find, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, py_int, re, Edit};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
const FAMILY: &str = "struct_retype_raw_offsets";
const LIMIT: usize = 4;

fn t(x: &[char]) -> String { x.iter().collect() }

fn width(kind: &str) -> Option<i128> {
    Some(match kind {
        "s8" | "u8" | "char" | "M2C_UNK8" => 1,
        "s16" | "u16" | "short" | "M2C_UNK16" => 2,
        "s32" | "u32" | "f32" | "int" | "float" | "long" | "M2C_UNK" | "M2C_UNK32" => 4,
        _ => return None,
    })
}

fn int0(text: &[char]) -> Option<i128> {
    if text.len() > 2 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X') { return py_int(&text[2..], 16) }
    if text.len() > 1 && text[0] == '0' && text.iter().any(|&c| c != '0') { return None }
    py_int(text, 10)
}

fn member(kind: &[char], pointers: &BTreeSet<Text>) -> Option<(Text, i128)> {
    let mut k: Text = vec![];
    let mut at = 0;
    for m in re(r"\bconst\b").find_all(kind) { k.extend_from_slice(&kind[at..m[0].unwrap()]); at = m[1].unwrap() }
    k.extend_from_slice(&kind[at..]);
    let k = strip(&k).to_vec();
    if k.last() == Some(&'*') { return Some((k, 4)) }
    if pointers.contains(&k) { return Some((k, 4)) }
    width(&t(&k)).map(|w| (k, w))
}

type Layout = (Vec<(i128, Text, i128)>, BTreeSet<i128>);

fn layout(accesses: &[(i128, Text)], pointers: &BTreeSet<Text>) -> Option<Layout> {
    let mut shapes: BTreeMap<i128, (Text, i128)> = BTreeMap::new();
    let mut counts: BTreeMap<i128, i64> = BTreeMap::new();
    let mut raw: BTreeSet<i128> = BTreeSet::new();
    for (offset, kind) in accesses {
        match member(kind, pointers) {
            None => { raw.insert(*offset); }
            Some(shape) => {
                if offset % shape.1 != 0 { raw.insert(*offset); } else {
                    let existing = shapes.entry(*offset).or_insert_with(|| shape.clone());
                    if *existing != shape { raw.insert(*offset); }
                }
            }
        }
        *counts.entry(*offset).or_default() += 1;
    }
    let mut keys: Vec<i128> = shapes.keys().copied().filter(|o| !raw.contains(o)).collect();
    keys.sort_by_key(|o| (-counts[o], *o));
    let mut kept: BTreeMap<i128, (Text, i128)> = BTreeMap::new();
    for offset in keys {
        let w = shapes[&offset].1;
        if kept.iter().all(|(other, k)| offset + w <= *other || *other + k.1 <= offset) {
            kept.insert(offset, shapes[&offset].clone());
        } else {
            raw.insert(offset);
        }
    }
    if kept.len() < 2 { return None }
    Some((kept.into_iter().map(|(o, (k, w))| (o, k, w)).collect(), raw))
}

fn record(name: &str, fields: &[(i128, Text, i128)]) -> Text {
    let (mut lines, mut at): (Vec<String>, i128) = (vec![], 0);
    for (offset, kind, w) in fields {
        if *offset > at { lines.push(format!("u8 pad_{:X}[0x{:X}];", at, offset - at)) }
        lines.push(format!("{} f{:X};", t(kind), offset));
        at = offset + w;
    }
    cs(&format!("typedef struct {{ {} }} {};\n", lines.join(" "), name))
}

/// `variants(source, name)`; `None`: Python would raise (see the module doc).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = &part.clean[part.opening..part.end];
    if re(r"\b(?:volatile|asm|__asm__)\b").search(body, 0).is_some() { return Some(vec![]) }
    let access = re(&format!(r"M2C_FIELD\(\s*({IDENT})\s*,\s*([^,()]+?)\s*\*\s*,\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)"));
    let mut per: BTreeMap<Text, Vec<(usize, usize, i128, Text)>> = BTreeMap::new();
    for hit in finditer(&access, &part.clean, part.opening, part.end) {
        let off = int0(group(&part.clean, &hit, 3))?;
        per.entry(group(&part.clean, &hit, 1).to_vec()).or_default().push((hit[0].unwrap(), hit[1].unwrap(), off, group(&part.clean, &hit, 2).to_vec()));
    }
    let mut outside = part.clean[..part.opening].to_vec();
    outside.extend_from_slice(&part.clean[part.end..]);
    let touches_global = re(r"(?<![\w.>])(?:D_[0-9A-Fa-f]{6,8}|g[A-Z]\w*)\b").search(body, 0).is_some();
    let pointers: BTreeSet<Text> = re(&format!(r"typedef[^;{{}}]*\(\s*\*\s*({IDENT})\s*\)\s*\(")).find_all(source).iter().map(|m| group(source, m, 1).to_vec()).collect();
    let mut found: Vec<(Text, Text, Vec<(i128, Text, i128)>, Vec<Edit>)> = vec![];
    for (base, items) in &per {
        let offs: BTreeSet<i128> = items.iter().map(|i| i.2).collect();
        let be = t(&escape(base));
        if offs.len() < 2 || re(&format!(r"&\s*{be}\b")).search(body, 0).is_some() { continue }
        let stores = re(&format!(r"M2C_FIELD\(\s*{be}\s*,[^;=]*?\)\s*(?:[-+*/|&^]|<<|>>)?=(?!=)")).search(body, 0).is_some();
        if !(touches_global && stores) { continue }
        let accesses: Vec<(i128, Text)> = items.iter().map(|i| (i.2, i.3.clone())).collect();
        let Some((lay, raw)) = layout(&accesses, &pointers) else { continue };
        let rec = cs(&format!("PtrRec_{}", t(base)));
        if re(&format!(r"\b{}\b", t(&rec))).search(&outside, 0).is_some() { continue }
        let spans: Vec<Edit> = items.iter().filter(|i| !raw.contains(&i.2))
            .map(|i| (i.0, i.1, cs(&format!("(({} *) {})->f{:X}", t(&rec), t(base), i.2)))).collect();
        found.push((base.clone(), rec, lay, spans));
    }
    let sp = find(source, name)?;
    let start = source[..sp.0].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let mut children = vec![];
    for (_, rec, lay, spans) in found.iter().take(LIMIT) {
        let mut edits = spans.clone();
        edits.push((start, start, record(&t(rec), lay)));
        children.push((FAMILY.to_string(), edit(source, &edits)));
    }
    if found.len() > 1 {
        let mut edits: Vec<Edit> = found.iter().flat_map(|f| f.3.iter().cloned()).collect();
        let all: Text = found.iter().flat_map(|f| record(&t(&f.1), &f.2)).collect();
        edits.push((start, start, all));
        children.push((FAMILY.to_string(), edit(source, &edits)));
    }
    Some(children)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "struct_retype_raw_offsets.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])),
        }),
        _ => None,
    }
}
