//! member_store_hoist.py: a store to a struct member moved up past the plain statements before it that read other members.
//! Complete for every argument.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, re, slice};
use super::wave3_m_util::{fullmatch, grp, strip};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "member_store_hoist";
const REACH: usize = 4;
const LIMIT: usize = 8;
const TYPES: &str = r"(?:u8|s8|u16|s16|u32|s32|int|char|short|unsigned|signed|f32|sizeof)";

/// `('v', name)` is `(false, name, [])`; `('m', base, field)` is `(true, base, field)`.
type Key = (bool, Text, Text);
type Effects = (Vec<Key>, Vec<Key>);

fn add(v: &mut Vec<Key>, k: Key) {
    if !v.contains(&k) { v.push(k); }
}

fn simple() -> String { format!(r"({IDENT}(?:\s*->\s*{IDENT})?)\s*([-+*&|^]|<<|>>)?=(?!=)\s*([^;{{}}]+?)\s*;") }
fn member() -> String { format!(r"\b({IDENT})\s*->\s*({IDENT})\b") }

/// `_effects(statement)`: (writes, reads), or `None`.
fn effects(statement: &[char]) -> Option<Effects> {
    let st = strip(statement);
    let found = fullmatch(&[&cs(&simple())], 0, st)?;
    let (lhs, rhs) = (grp(st, &found, 1).unwrap(), grp(st, &found, 3).unwrap());
    let compound = grp(st, &found, 2).is_some();
    let unary = r"(?:^|[=(,?:!~<>+\-/%|^&*])\s*";
    if re(&format!(r"\[|\.|{unary}[&*]|\+\+|--|\bvolatile\b|\b{IDENT}\s*\(")).search(rhs, 0).is_some()
        || re(r"\b(?:return|goto|break|continue)\b").search(rhs, 0).is_some() { return None; }
    let lhs = strip(lhs);
    let mem = fullmatch(&[&cs(&member())], 0, lhs);
    let write: Key = match &mem {
        Some(m) => (true, grp(lhs, m, 1).unwrap().to_vec(), grp(lhs, m, 2).unwrap().to_vec()),
        None => (false, lhs.to_vec(), vec![]),
    };
    let mut reads: Vec<Key> = vec![];
    if compound { add(&mut reads, write.clone()); }
    let mre = re(&member());
    let mut spaced = vec![];
    let mut last = 0;
    for h in mre.find_all(rhs) {
        add(&mut reads, (true, grp(rhs, &h, 1).unwrap().to_vec(), grp(rhs, &h, 2).unwrap().to_vec()));
        spaced.extend_from_slice(&rhs[last..h[0].unwrap()]);
        spaced.push(' ');
        last = h[1].unwrap();
    }
    spaced.extend_from_slice(&rhs[last..]);
    for h in re(IDENT).find_all(&spaced) {
        let id = grp(&spaced, &h, 0).unwrap();
        if fullmatch(&[&cs(TYPES)], 0, id).is_none() { add(&mut reads, (false, id.to_vec(), vec![])); }
    }
    if let Some(m) = &mem { add(&mut reads, (false, grp(lhs, m, 1).unwrap().to_vec(), vec![])); }
    Some((vec![write], reads))
}

fn touches(key: &Key, e: &Effects) -> bool {
    let all: Vec<&Key> = e.0.iter().chain(e.1.iter()).collect();
    if all.contains(&key) { return true; }
    key.0 && all.iter().any(|o| o.0 && o.2 == key.2)
}

fn commutes(moved: &Effects, passed: &Effects) -> bool {
    if moved.0.iter().any(|k| touches(k, passed)) { return false; }
    !passed.0.iter().any(|k| touches(k, moved))
}

fn rfind(t: &[char], c: char, hi: usize) -> isize {
    (0..hi.min(t.len())).rev().find(|&i| t[i] == c).map_or(-1, |i| i as isize)
}

fn rstrip_len(t: &[char]) -> usize {
    let mut n = t.len();
    while n > 0 && py_isspace(t[n - 1]) { n -= 1; }
    n
}

/// `variants(source, name)`. Complete.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let base = part.opening + 1;
    let store_re = re(&format!(r"({IDENT}\s*->\s*{IDENT})\s*([-+*&|^]|<<|>>)?=(?!=)\s*([^;{{}}]+?)\s*;"));
    let mut result = vec![];
    for store in finditer(&store_re, clean, base, part.end) {
        let (s0, s1) = (store[0].unwrap(), store[1].unwrap());
        let line_start = (rfind(clean, '\n', s0) + 1) as usize;
        if !strip(&clean[line_start..s0]).is_empty() { continue; }
        let before = &clean[base..line_start.max(base)];
        let before = &before[..rstrip_len(before)];
        if !matches!(before.last(), Some(';') | Some('{')) { continue; }
        let Some(moved) = effects(&clean[s0..s1]) else { continue };
        let mut passed = 0usize;
        let mut cursor = line_start;
        while passed < REACH {
            let seg = &clean[base..cursor.max(base)];
            let head = &seg[..rstrip_len(seg)];
            if head.last() != Some(&';') { break; }
            let start = (rfind(head, ';', head.len() - 1).max(rfind(head, '{', head.len())).max(rfind(head, '}', head.len())) + 1) as usize;
            let absolute = base + start;
            let text = &clean[absolute..base + head.len()];
            let lead = text.iter().take_while(|&&c| py_isspace(c)).count();
            let line = (rfind(clean, '\n', absolute + text.len() - (text.len() - lead)) + 1) as usize;
            if !strip(slice(clean, line, absolute + lead)).is_empty() { break; }
            let Some(fx) = effects(strip(text)) else { break };
            if !commutes(&moved, &fx) { break; }
            passed += 1;
            cursor = line;
            let mut moved_text = source[line_start..s1].to_vec();
            let tail = source.get(s1).copied();
            let removal_end = s1 + (tail == Some('\n')) as usize;
            if moved_text.last() != Some(&'\n') { moved_text.push('\n'); }
            let mut rest = source[..line_start].to_vec();
            rest.extend_from_slice(&source[removal_end.min(source.len())..]);
            let mut child = rest[..line].to_vec();
            child.extend_from_slice(&moved_text);
            child.extend_from_slice(&rest[line..]);
            result.push((cs(FAMILY), child));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_store_hoist.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
