//! member_alias_pair.py: a word stored through a raw offset next to a scalar global's read, as a structure member and a
//! one-member record. Texts are `&[char]`, offsets code points. Outer `None` of `variants`: Python raises (a `NUMBER` with
//! a suffix or a leading zero cannot be read by `int(x, 0)`): keep the Python.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::line_scan::{lines, Line};
use super::pattern_repairs::{re, re_m, slice, Edit};
use super::wave3_m_util::{grp, join};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "member_alias_pair";
const LIMIT: usize = 8;
const NEAR: usize = 12;
const TYPE: &str = r"unsigned\s+short|unsigned\s+int|short|s32|u32|int|s16|u16";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn size_of(t: &[char]) -> usize {
    let n: String = t.iter().collect();
    match n.as_str() {
        "s32" | "u32" | "int" | "unsigned int" => 4,
        _ => 2,
    }
}

/// `_norm(type_)`: whitespace runs as one space.
fn norm(t: &[char]) -> Text {
    let mut out = vec![];
    let mut space = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            space = true;
        } else {
            if space {
                out.push(' ');
            }
            space = false;
            out.push(c);
        }
    }
    if space {
        out.push(' ');
    }
    out
}

fn typedef_name(prefix: &str, type_: &[char], extra: &str) -> Text {
    let n: String = norm(type_).iter().map(|&c| if c == ' ' { '_' } else { c }).collect();
    cs(&format!("__repair_{prefix}_{n}{extra}"))
}

/// `int(x, 0)` of a `NUMBER` match: `None` when Python raises (a suffix, a leading zero) or the value is huge.
fn int0(s: &[char]) -> Option<u128> {
    let st: String = s.iter().collect();
    if let Some(h) = st.strip_prefix("0x").or_else(|| st.strip_prefix("0X")) {
        return u128::from_str_radix(h, 16).ok();
    }
    if !st.chars().all(|c| c.is_ascii_digit()) || (st.len() > 1 && st.starts_with('0') && st.chars().any(|c| c != '0')) {
        return None;
    }
    st.parse::<u128>().ok()
}

#[derive(Clone)]
struct Store {
    lhs: (usize, usize),
    ty: Text,
    var: Text,
    off: u128,
}

struct Global {
    indent: Text,
    ty: Text,
    start: usize,
    end: usize,
}

fn uses(text: &[char], name: &[char]) -> Vec<(usize, usize)> {
    re(&format!(r"(?<![\w.>])({})(?![\w])", esc(name))).find_all(text).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect()
}

fn block_free(body: &[Line], i: usize, u: usize) -> bool {
    let r = re(r"[{}]|\bgoto\b|\breturn\b");
    !(i..u).any(|k| r.search(&body[k].text, 0).is_some())
}

type Kinds = Vec<((Text, u128), Text)>;

fn kind_of<'a>(kinds: &'a Kinds, key: &(Text, u128)) -> &'a Text {
    &kinds.iter().find(|(k, _)| k == key).unwrap().1
}

/// `_build(source, start, body, glob, kinds, chosen)`.
fn build(source: &[char], start: usize, body: &[Line], gname: &[char], decl: &Global, gtype: &[char], record: &[char], kinds: &Kinds, chosen: &[(usize, Store)]) -> Option<Text> {
    let mut edits: Vec<Edit> = vec![];
    for (index, hit) in chosen {
        let line = &body[*index];
        let member = kind_of(kinds, &(norm(&hit.ty), hit.off));
        edits.push((line.start + hit.lhs.0, line.start + hit.lhs.1, join(&[&cs("((("), member, &cs(" *) "), &hit.var, &cs(")->value)")])));
    }
    for line in body {
        for (s, e) in uses(&line.text, gname) {
            edits.push((line.start + s, line.start + e, join(&[gname, &cs(".value")])));
        }
    }
    let mut spans: Vec<(usize, usize)> = edits.iter().map(|(s, e, _)| (*s, *e)).collect();
    spans.sort();
    if spans.windows(2).any(|w| w[0].1 > w[1].0) {
        return None;
    }
    let mut keys: Vec<(Text, u128)> = chosen.iter().map(|(_, h)| (norm(&h.ty), h.off)).collect();
    keys.sort();
    keys.dedup();
    let mut typedefs: Text = vec![];
    for (t, off) in &keys {
        let pad = if *off != 0 { cs(&format!("char pad[{off}]; ")) } else { vec![] };
        typedefs.extend(join(&[&cs("typedef struct { "), &pad, t, &cs(" value; } "), kind_of(kinds, &(t.clone(), *off)), &cs(";\n")]));
    }
    let head_src = &source[..start];
    let marker = join(&[&cs("} "), record, &cs(";")]);
    if super::pattern_repairs::find_text(head_src, &marker, 0).is_none() {
        typedefs.extend(join(&[&cs("typedef struct { "), gtype, &cs(" value; } "), record, &cs(";\n")]));
    }
    let mut head = head_src[..decl.start].to_vec();
    head.extend(typedefs);
    head.extend(join(&[&decl.indent, &cs("extern "), record, &cs(" "), gname, &cs(";")]));
    head.extend_from_slice(&head_src[decl.end..]);
    let rel: Vec<Edit> = edits.into_iter().map(|(s, e, r)| (s - start, e - start, r)).collect();
    head.extend(edit(&source[start..], &rel));
    Some(head)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some()
        || super::pattern_repairs::contains(&part.clean, "__repair_member_")
    {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let before = slice(clean, 0, part.opening);
    let start = ([';', '}'].iter().map(|&ch| clean[..part.opening].iter().rposition(|&c| c == ch).map_or(-1, |p| p as isize)).max().unwrap() + 1) as usize;
    let body = lines(&part, source);
    let mut outside: Text = clean[..start].to_vec();
    outside.extend_from_slice(&clean[part.end..]);
    let extern_re = re_m(&format!(r"^([ \t]*)extern\s+({TYPE})\s+({IDENT})\s*;[ \t]*$"));
    let mut declared: Vec<(Text, Global)> = vec![];
    for m in extern_re.find_all(&clean[..start]) {
        let gname = clean[m[6].unwrap()..m[7].unwrap()].to_vec();
        let n = re(&format!(r"(?<![\w.]){}\b", esc(&gname))).find_all(&outside).len();
        let inside = re(&format!(r"\b{}\b", esc(&gname))).search(slice(clean, start, part.opening), 0).is_some();
        if n == 1 && !inside {
            let g = Global { indent: clean[m[2].unwrap()..m[3].unwrap()].to_vec(), ty: clean[m[4].unwrap()..m[5].unwrap()].to_vec(), start: m[0].unwrap(), end: m[1].unwrap() };
            if let Some(e) = declared.iter_mut().find(|(k, _)| *k == gname) {
                e.1 = g;
            } else {
                declared.push((gname, g));
            }
        }
    }
    if declared.is_empty() {
        return Some(vec![]);
    }
    let mut volatile: Vec<Text> = vec![];
    for m in re(&format!(r"\bvolatile\b[^;]*?\b({IDENT})\s*;")).find_all(before) {
        volatile.push(before[m[2].unwrap()..m[3].unwrap()].to_vec());
    }
    let store = re(&format!(
        r"(\*\s*\(\s*\(\s*({TYPE})\s*\*\s*\)\s*\(+\s*\(\s*(?:char|u8|s8)\s*\*\s*\)\s*({IDENT})\s*\)?\s*\+\s*({NUMBER})\s*\)+\s*\))\s*=(?!=)"
    ));
    let store_plain = re(&format!(
        r"(\*\s*\(\s*({TYPE})\s*\*\s*\)\s*\(+\s*\(\s*(?:char|u8|s8)\s*\*\s*\)\s*({IDENT})\s*\+\s*({NUMBER})\s*\)+)\s*=(?!=)"
    ));
    let member_store = re(&format!(
        r"^[ \t]*\(?{IDENT}(?:\s*\[[^\]\n]*\])?(?:\s*(?:->|\.)\s*{IDENT}(?:\s*\[[^\]\n]*\])?)+\s*\)?\s*=(?!=)"
    ));
    let brace = re(r"[{}]");
    let mut stores: Vec<(usize, Store)> = vec![];
    for (index, line) in body.iter().enumerate() {
        if brace.search(&line.text, 0).is_some() || line.text.iter().filter(|&&c| c == '=').count() < 1 {
            continue;
        }
        let hit = store.search(&line.text, 0).or_else(|| store_plain.search(&line.text, 0));
        let Some(hit) = hit else { continue };
        if hit[0].unwrap() != line.indent().len() {
            continue;
        }
        let ty = grp(&line.text, &hit, 2).unwrap().to_vec();
        let off = int0(grp(&line.text, &hit, 4).unwrap())?;
        if off % size_of(&norm(&ty)) as u128 != 0 {
            continue;
        }
        stores.push((index, Store { lhs: (hit[2].unwrap(), hit[3].unwrap()), ty, var: grp(&line.text, &hit, 3).unwrap().to_vec(), off }));
    }
    let member_stores: Vec<usize> = (0..body.len()).filter(|&i| brace.search(&body[i].text, 0).is_none() && member_store.match_at(&body[i].text, 0).is_some()).collect();
    if stores.is_empty() && member_stores.is_empty() {
        return Some(vec![]);
    }
    let mut results: Vec<(String, Text)> = vec![];
    for (gname, decl) in &declared {
        if volatile.contains(gname) {
            continue;
        }
        let users: Vec<usize> = (0..body.len()).filter(|&i| !uses(&body[i].text, gname).is_empty()).collect();
        if users.is_empty() {
            continue;
        }
        let near: Vec<(usize, Store)> = stores
            .iter()
            .filter(|(i, _)| users.iter().any(|&u| u > *i && u - *i <= NEAR && block_free(&body, *i, u)))
            .cloned()
            .collect();
        if near.is_empty() {
            if member_stores.iter().any(|&i| users.iter().any(|&u| u > i && u - i <= NEAR && block_free(&body, i, u))) {
                let gt = norm(&decl.ty);
                let text = build(source, start, &body, gname, decl, &gt, &typedef_name("global", &gt, ""), &vec![], &[]);
                if let Some(text) = text {
                    if !text.is_empty() && !results.iter().any(|(f, t)| f == FAMILY && *t == text) {
                        results.push((FAMILY.into(), text));
                    }
                    if results.len() >= LIMIT {
                        return Some(results);
                    }
                }
            }
            continue;
        }
        let gtype = norm(&decl.ty);
        let record = typedef_name("global", &gtype, "");
        let mut kinds: Kinds = vec![];
        for (_, hit) in &near {
            let key = (norm(&hit.ty), hit.off);
            let value = typedef_name("member", &hit.ty, &format!("_{:X}", hit.off));
            if let Some(e) = kinds.iter_mut().find(|(k, _)| *k == key) {
                e.1 = value;
            } else {
                kinds.push((key, value));
            }
        }
        let mut children: Vec<Vec<(usize, Store)>> = vec![];
        if near.len() > 1 {
            children.push(near.clone());
        }
        let mut sorted = near.clone();
        sorted.sort_by_key(|p| std::cmp::Reverse(p.0));
        children.extend(sorted.into_iter().map(|p| vec![p]));
        for chosen in children {
            if let Some(text) = build(source, start, &body, gname, decl, &gtype, &record, &kinds, &chosen) {
                if !text.is_empty() && !results.iter().any(|(f, t)| f == FAMILY && *t == text) {
                    results.push((FAMILY.into(), text));
                }
            }
            if results.len() >= LIMIT {
                return Some(results);
            }
        }
    }
    Some(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_alias_pair.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
