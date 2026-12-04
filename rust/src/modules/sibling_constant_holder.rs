//! sibling_constant_holder.py: a literal stored to the same place in sibling blocks, held in a local.
//! Complete for every argument; a literal Python's `int(text, 0)` rejects (`010`) is handed back ("ni").
use super::csource::{blank, find};
use super::goto_structure_repairs::Arena;
use super::pattern_repairs::{close, group, re, slice};
use super::wave24a_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "sibling_constant_holder";
const LIMIT: usize = 24;
const MAX_PLACES: usize = 4;

type Place = (bool, Text, Text);
type Found = Vec<(Place, (usize, usize, usize))>;

fn place_of(lhs: &[char]) -> Option<Place> {
    if let Some(h) = fullmatch(r"M2C_FIELD\s*\(\s*(?P<base>[A-Za-z_]\w*)\s*,\s*(?P<type>[^,()]+?)\s*,\s*(?P<at>\w+)\s*\)", lhs) {
        let ty: Text = group(lhs, &h, 2).iter().copied().filter(|&c| c != ' ').collect();
        return Some((true, ty, group(lhs, &h, 3).to_vec()));
    }
    let h = fullmatch(r"(?P<base>[A-Za-z_]\w*)\s*->\s*(?P<at>[A-Za-z_]\w*(?:\.[A-Za-z_]\w*)*)", lhs)?;
    Some((false, vec![], group(lhs, &h, 2).to_vec()))
}

/// Whether `int(value.rstrip('uU'), 0)` is non-zero; `Err` when Python raises ValueError (a leading zero before more digits).
fn nonzero(value: &[char]) -> Result<bool, ()> {
    let mut v: &[char] = value;
    while let Some(&c) = v.last() {
        if c == 'u' || c == 'U' {
            v = &v[..v.len() - 1];
        } else {
            break;
        }
    }
    let v = if v.first() == Some(&'-') { &v[1..] } else { v };
    if v.len() > 1 && v[0] == '0' && (v[1] == 'x' || v[1] == 'X') {
        return Ok(v[2..].iter().any(|&c| c != '0'));
    }
    if v.len() > 1 && v[0] == '0' {
        return if v.iter().all(|&c| c == '0') { Ok(false) } else { Err(()) };
    }
    Ok(v.iter().any(|&c| c != '0'))
}

fn stores(a: &Arena, source: &[char], clean: &[char], block: usize) -> Result<Found, ()> {
    let mut found: Found = vec![];
    for &s in &a.lists[block] {
        let stmt = &a.sts[s];
        if stmt.kind != "simple" {
            continue;
        }
        let text = slice(clean, stmt.start, stmt.end);
        let Some(hit) = fullmatch(r"\s*([^;={}]+?)\s*(?<![-+*/%&|^<>!])=(?!=)\s*([^;={}]+?)\s*;", text) else { continue };
        let (v0, v1) = (stmt.start + hit[4].unwrap(), stmt.start + hit[5].unwrap());
        let value = slice(source, v0, v1);
        let Some(place) = place_of(slice(source, stmt.start + hit[2].unwrap(), stmt.start + hit[3].unwrap())) else { continue };
        if fullmatch(r"-?(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?", value).is_some() && nonzero(value)? && !found.iter().any(|f| f.0 == place) {
            found.push((place, (v0, v1, stmt.start)));
        }
    }
    Ok(found)
}

fn combinations(places: &[Place], size: usize) -> Vec<Vec<Place>> {
    fn go(places: &[Place], size: usize, from: usize, cur: &mut Vec<Place>, out: &mut Vec<Vec<Place>>) {
        if cur.len() == size {
            out.push(cur.clone());
            return;
        }
        for i in from..places.len() {
            cur.push(places[i].clone());
            go(places, size, i + 1, cur, out);
            cur.pop();
        }
    }
    let mut out = vec![];
    go(places, size, 0, &mut vec![], &mut out);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(Text, Text)>, ()> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return Ok(vec![]) };
    let mut a = Arena::empty();
    let Ok(root) = a.parse(&clean, opening + 1, end - 1) else { return Ok(vec![]) };
    let mut order = vec![];
    a.blocks(root, &mut order);
    let mut found: Vec<Found> = vec![];
    for block in order {
        if block == root {
            continue;
        }
        let s = stores(&a, source, &clean, block)?;
        if !s.is_empty() {
            found.push(s);
        }
    }
    let mut groups: Vec<(Vec<Place>, BTreeSet<usize>)> = vec![];
    for first in 0..found.len() {
        for second in first + 1..found.len() {
            let shared: Vec<Place> = found[first].iter().map(|f| f.0.clone()).filter(|p| found[second].iter().any(|f| &f.0 == p)).collect();
            if !shared.is_empty() {
                match groups.iter_mut().find(|g| g.0 == shared) {
                    Some(g) => {
                        g.1.insert(first);
                        g.1.insert(second);
                    }
                    None => groups.push((shared, BTreeSet::from([first, second]))),
                }
            }
        }
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.0.len()));
    let mut held = String::new();
    for number in 1.. {
        let n = if number == 1 { "held".to_string() } else { format!("held{number}") };
        if re(&format!(r"\b{n}\b")).search(&clean, 0).is_none() {
            held = n;
            break;
        }
    }
    let held_t = cs(&held);
    let mut out: Vec<(Text, Text)> = vec![];
    for (shared, members) in &groups {
        let places = &shared[..shared.len().min(MAX_PLACES)];
        for size in (1..=places.len()).rev() {
            for chosen in combinations(places, size) {
                let mut edits: Vec<(usize, usize, Text)> = vec![];
                for &member in members {
                    for place in &chosen {
                        let (start, stop, statement) = found[member].iter().find(|f| &f.0 == place).unwrap().1;
                        let line = source[..statement].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                        let indent = &source[line..statement];
                        let gap: Text = if indent.iter().all(|&c| crate::scan::py_isspace(c)) { std::iter::once('\n').chain(indent.iter().copied()).collect() } else { vec![' '] };
                        let mut ins = held_t.clone();
                        ins.extend(cs(" = "));
                        ins.extend_from_slice(&source[start..stop]);
                        ins.push(';');
                        ins.extend(gap);
                        edits.push((statement, statement, ins));
                        edits.push((start, stop, held_t.clone()));
                    }
                }
                edits.sort();
                let mut text = source.to_vec();
                for (start, stop, new) in edits.iter().rev() {
                    let mut next = text[..*start].to_vec();
                    next.extend_from_slice(new);
                    next.extend_from_slice(&text[(*stop).min(text.len())..]);
                    text = next;
                }
                let mut next = text[..opening + 1].to_vec();
                next.extend(cs("\n    s32 "));
                next.extend_from_slice(&held_t);
                next.push(';');
                next.extend_from_slice(&text[opening + 1..]);
                let text = next;
                if out.iter().all(|(_, seen)| *seen != text) {
                    out.push((cs(FAMILY), text));
                }
                if out.len() >= LIMIT {
                    return Ok(out);
                }
            }
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sibling_constant_holder.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let Ok(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
