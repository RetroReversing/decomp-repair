//! display_cursor_record_repairs.py: a display-list cursor the game advanced one command at a time, a record pointer, each
//! command's words its members. Complete; `None` ("keep the Python") where the Python raises (`int('010', 0)`) or a number
//! does not fit an i128.
use super::cs;
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, py_int, re, re_m, slice, Edit};
use super::escape;
use crate::scan::py_isspace;
use std::collections::BTreeMap;

type Text = Vec<char>;
type Span = (usize, usize);
type R<T> = Result<T, ()>;

const FAMILY: &str = "display_cursor_record";
const AFTER_FAMILY: &str = "display_cursor_record_after";
const ORDERED_FAMILY: &str = "display_cursor_record_ordered";
const LIMIT: usize = 4;
const RECORD: &str = "CursorRecord";
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|\d+";

fn ch(s: &str) -> Text {
    s.chars().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `int(text, 0)` for `0x..` hex or decimal digits (a leading zero before other digits raises in Python).
pub fn number(t: &[char]) -> R<i128> {
    if t.len() > 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(&t[2..], 16).ok_or(());
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return Err(());
    }
    py_int(t, 10).ok_or(())
}

pub fn statements(clean: &[char], start: usize, end: usize) -> Vec<Span> {
    let (mut out, mut begin) = (vec![], start);
    for i in start..end.min(clean.len()) {
        let c = clean[i];
        if c == '{' || c == '}' {
            begin = i + 1;
        } else if c == ';' {
            let seg = &clean[begin.min(i + 1)..i + 1];
            if !strip(seg).is_empty() {
                let lead = seg.iter().take_while(|&&c| py_isspace(c)).count();
                out.push((begin + lead, i + 1));
            }
            begin = i + 1;
        }
    }
    out
}

pub struct Store {
    pub pointer: Text,
    pub offset: i128,
    pub value: Text,
}

pub fn store_of(text: &[char], records: &BTreeMap<Text, (Text, i128)>) -> R<Option<Store>> {
    let raw = format!(
        r"\*\s*\(\s*\(\s*(?:s32|u32)\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*({IDENT})\s*\)\s*\+\s*({NUMBER})\s*\)\s*\)\s*=(?!=)\s*([^;]+?)\s*;\Z"
    );
    if let Some(s) = re(&raw).match_at(text, 0) {
        return Ok(Some(Store { pointer: group(text, &s, 1).to_vec(), offset: number(group(text, &s, 2))?, value: group(text, &s, 3).to_vec() }));
    }
    let member = format!(
        r"(?:\(\s*\(\s*({IDENT})\s*\*\s*\)\s*({IDENT})\s*\)\s*->|\(\s*\*\s*\(\s*\(\s*({IDENT})\s*\*\s*\)\s*({IDENT})\s*\)\s*\)\s*\.)\s*({IDENT})\s*=(?!=)\s*([^;]+?)\s*;\Z"
    );
    if let Some(m) = re(&member).match_at(text, 0) {
        let (kind, pointer) = if m[2].is_some() { (group(text, &m, 1), group(text, &m, 2)) } else { (group(text, &m, 3), group(text, &m, 4)) };
        if let Some((mem, off)) = records.get(kind) {
            if mem.as_slice() == group(text, &m, 5) {
                return Ok(Some(Store { pointer: pointer.to_vec(), offset: *off, value: group(text, &m, 6).to_vec() }));
            }
        }
    }
    Ok(None)
}

pub fn records_of(clean: &[char]) -> R<BTreeMap<Text, (Text, i128)>> {
    let r = re(&format!(
        r"typedef\s+struct\s*\{{\s*(?:(?:unsigned\s+char|u8|char)\s+{IDENT}\s*\[\s*({NUMBER})\s*\]\s*;\s*)?(?:int|s32|u32|unsigned(?:\s+int)?)\s+({IDENT})\s*;\s*\}}\s*({IDENT})\s*;"
    ));
    let mut out = BTreeMap::new();
    for m in r.find_all(clean) {
        let pad = if m[2].is_some() { number(group(clean, &m, 1))? } else { 0 };
        out.insert(group(clean, &m, 3).to_vec(), (group(clean, &m, 2).to_vec(), pad));
    }
    Ok(out)
}

struct Group {
    root: Text,
    base: Vec<(Text, i128)>,
    stores: Vec<(usize, Text, i128, i128)>,
    advances: Vec<(usize, Text, i128)>,
}

fn base_get(g: &Group, n: &[char]) -> Option<i128> {
    g.base.iter().find(|(k, _)| k == n).map(|x| x.1)
}

fn plan(clean: &[char], spans: &[Span], cursor: &[char], scale: i128, records: &BTreeMap<Text, (Text, i128)>, minimum: i128, roots: Option<&[Text]>) -> R<Vec<Group>> {
    let c = esc(cursor);
    let read = re(&format!(r"({IDENT})\s*=\s*{c}\s*;\Z"));
    let write = re(&format!(r"{c}\s*=\s*({IDENT})\s*(?:\+\s*({NUMBER})\s*)?;\Z"));
    let derived = re(&format!(r"({IDENT})\s*=\s*({IDENT})\s*\+\s*({NUMBER})\s*;\Z"));
    let mut groups: Vec<Group> = vec![];
    for (index, &(a, b)) in spans.iter().enumerate() {
        let text = &clean[a..b];
        if let Some(hit) = read.match_at(text, 0) {
            let x = group(text, &hit, 1).to_vec();
            groups.push(Group { root: x.clone(), base: vec![(x, 0)], stores: vec![], advances: vec![] });
            continue;
        }
        if let Some(d) = derived.match_at(text, 0) {
            let (y, x) = (group(text, &d, 1), group(text, &d, 2));
            if y != cursor {
                for g in groups.iter_mut() {
                    if let Some(bx) = base_get(g, x) {
                        if base_get(g, y).is_none() {
                            let k = number(group(text, &d, 3))?;
                            g.base.push((y.to_vec(), bx + k * scale));
                            break;
                        }
                    }
                }
                continue;
            }
        }
        if let Some(s) = store_of(text, records)? {
            for g in groups.iter_mut() {
                if let Some(bp) = base_get(g, &s.pointer) {
                    if s.offset % 4 == 0 {
                        g.stores.push((index, s.pointer.clone(), s.offset, bp + s.offset));
                        break;
                    }
                }
            }
            continue;
        }
        if let Some(w) = write.match_at(text, 0) {
            let p = group(text, &w, 1);
            for g in groups.iter_mut() {
                if let Some(bp) = base_get(g, p) {
                    let k = if w[4].is_some() { number(group(text, &w, 2))? } else { 0 };
                    let total = bp + k * scale;
                    if total % 8 == 0 && total > 0 {
                        g.advances.push((index, g.root.clone(), total / 8));
                    }
                    break;
                }
            }
        }
    }
    Ok(groups
        .into_iter()
        .filter(|g| g.advances.len() as i128 >= minimum && !g.stores.is_empty() && roots.map_or(true, |r| r.contains(&g.root)))
        .collect())
}

fn blocks_between(text: &[char]) -> bool {
    re(r"[{}]|\b(?:if|else|while|for|goto|return)\b|:").search(text, 0).is_some()
}

fn rewrite(source: &[char], part: &View, spans: &[Span], groups: &[Group], after: bool, cursor: &[char], records: &BTreeMap<Text, (Text, i128)>, scale: i128, ordered: bool) -> R<Option<Vec<Edit>>> {
    let clean = &part.clean;
    let mut edits: Vec<Edit> = vec![];
    let mut moved = 0;
    for g in groups {
        let stores = &g.stores;
        let mut slots: BTreeMap<usize, usize> = stores.iter().map(|s| (s.0, s.0)).collect();
        if ordered {
            let mut positions: Vec<usize> = stores.iter().map(|s| s.0).collect();
            positions.sort();
            if blocks_between(slice(clean, spans[positions[0]].0, spans[*positions.last().unwrap()].1)) {
                continue;
            }
            let mut by_offset: Vec<&(usize, Text, i128, i128)> = stores.iter().collect();
            by_offset.sort_by_key(|s| s.3);
            slots = by_offset.iter().enumerate().map(|(k, item)| (item.0, positions[k])).collect();
            if slots.iter().all(|(o, n)| o == n) {
                continue;
            }
            moved += 1;
        }
        let mut by_command: BTreeMap<i128, Vec<usize>> = BTreeMap::new();
        for (index, _, _, absolute) in stores {
            by_command.entry(absolute / 8).or_default().push(slots[index]);
        }
        for (index, pointer, off, _) in stores {
            let (a, b) = spans[*index];
            let store = store_of(&clean[a..b], records)?.unwrap();
            let value = store.value;
            let start = (a..clean.len()).find(|&i| clean[i..].starts_with(&value)).unwrap();
            let member = format!("((({RECORD} *) {})[{}].w{})", st(pointer), off / 8, (off % 8) / 4);
            let (c, d) = spans[slots[index]];
            let inner = &member[1..member.len() - 1];
            edits.push((c, d, cat(&[&ch(inner), &ch(" = "), slice(source, start, start + value.len()), &ch(";")])));
        }
        let mut placed: Vec<i128> = vec![];
        for (index, pointer, command) in &g.advances {
            let (a, b) = spans[*index];
            let Some(stores) = by_command.get(&(command - 1)) else { continue };
            if stores.is_empty() || placed.contains(command) {
                continue;
            }
            placed.push(*command);
            let target = if after { *stores.iter().max().unwrap() } else { *stores.iter().min().unwrap() };
            if target == *index {
                continue;
            }
            let (low, high) = if *index < target { (*index, target) } else { (target, *index) };
            if blocks_between(slice(clean, spans[low].0, spans[high].1)) {
                continue;
            }
            let text = cat(&[cursor, &ch(" = "), pointer, &ch(&format!(" + {:#x};", command * 8 / scale))]);
            edits.push((a, b, vec![]));
            if after {
                edits.push((spans[target].1, spans[target].1, cat(&[&ch("\n    "), &text])));
            } else {
                edits.push((spans[target].0, spans[target].0, cat(&[&text, &ch("\n    ")])));
            }
            moved += 1;
        }
    }
    Ok(if moved > 0 { Some(edits) } else { None })
}

/// `variants(source, name, header='', minimum=2, roots=None)`; `Err`: keep the Python.
pub fn variants(source: &[char], name: &[char], header: &[char], minimum: i128, roots: Option<&[Text]>) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    if re(&format!(r"\b{RECORD}\b")).search(&cat(&[header, clean]), 0).is_some() {
        return Ok(vec![]);
    }
    let spans = statements(clean, part.opening + 1, part.end - 1);
    let mut result: Vec<(String, Text)> = vec![];
    let head = &clean[..part.opening];
    let records = records_of(head)?;
    let pointer_re = re_m(&format!(r"^[ \t]*extern\s+(void|char|s8|u8|s32|u32|int|unsigned)\s*\*\s*(?:volatile\s+)?({IDENT})\s*;"));
    for pointer in finditer(&pointer_re, head, 0, head.len()) {
        let cursor = group(head, &pointer, 2).to_vec();
        let kind = st(group(head, &pointer, 1));
        let scale: i128 = if ["s32", "u32", "int", "unsigned"].contains(&kind.as_str()) { 4 } else { 1 };
        let groups = plan(clean, &spans, &cursor, scale, &records, minimum, roots)?;
        if groups.is_empty() {
            continue;
        }
        for (after, ordered, family) in [(false, true, ORDERED_FAMILY), (false, false, FAMILY), (true, false, AFTER_FAMILY)] {
            let Some(mut edits) = rewrite(source, &part, &spans, &groups, after, &cursor, &records, scale, ordered)? else { continue };
            let typedef = format!("typedef struct {{ s32 w0; s32 w1; }} {RECORD};\n");
            let mut all: Vec<Edit> = vec![(pointer[0].unwrap(), pointer[1].unwrap(), cat(&[&ch(&typedef), &ch(&format!("extern {RECORD} *")), &cursor, &ch(";")]))];
            all.append(&mut edits);
            all.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
            result.push((family.to_string(), edit(source, &all)));
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "display_cursor_record_repairs.variants" => {
            let header = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            let minimum = if a.len() > 3 { int(a[3]) as i128 } else { 2 };
            let roots: Option<Vec<Text>> = if a.len() > 4 && a[4] != "none" { Some(items(a[4]).into_iter().map(text).collect()) } else { None };
            let r = variants(&text(a[0]), &text(a[1]), &header, minimum, roots.as_deref()).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
