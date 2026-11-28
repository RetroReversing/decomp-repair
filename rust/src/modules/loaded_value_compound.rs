//! loaded_value_compound.py: a value loaded into a local only to update the place it came from, written as the compound
//! assignment it was. `variants(source, name)`; `None` where `brace_pairs` hands back (a range outside the text).
use super::arm_block_support::{brace_pairs, statements, IDENT};
use super::csource::{sub, strip};
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use std::collections::BTreeMap;

type Text = Vec<char>;
type Edits = Vec<(usize, usize, Text)>;
const FAMILY: &str = "loaded_value_compound";
const LIMIT: usize = 8;
const SCALAR: &str = r"(?:(?:un)?signed\s+)?(?:u8|s8|u16|s16|u32|s32|u64|s64|f32|f64|char|short|int|long|float|double)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn word(name: &[char]) -> Regex {
    re(&format!(r"(?<![\w.])(?<!->){}\b", st(&escape(name))))
}

fn fullmatch(p: &str, t: &[char]) -> bool {
    re(&format!("(?:{p})\\Z")).match_at(t, 0).is_some()
}

fn declared(text: &[char], name: &[char]) -> Option<Text> {
    let r = re_m(&format!(r"^[ \t]*(?:extern\s+|register\s+)?(?P<type>{SCALAR})\s+{}\s*;", st(&escape(name))));
    let m = r.search(text, 0)?;
    Some(group(text, &m, r.names["type"]).to_vec())
}

fn pure(text: &[char]) -> bool {
    if re(r"\+\+|--|(?<![=!<>])=(?!=)").search(text, 0).is_some() {
        return false;
    }
    let call = re(&format!(r"(?<![\w.])({IDENT})\s*\("));
    !call.find_all(text).iter().any(|m| {
        let g = group(text, m, 1);
        g != cs("M2C_FIELD") && g != cs("sizeof")
    })
}

fn is_group(text: &[char]) -> bool {
    text.first() == Some(&'(') && close(text, 0, '(', ')') == Some(text.len())
}

fn split(rhs: &[char], local: &[char]) -> Option<(char, Text)> {
    let w = st(&escape(local));
    let pats = [
        (format!(r"^(?P<x>.+?)\s*(?P<op>[-+*|&^])\s*{w}$"), "+*|&^"),
        (format!(r"^{w}\s*(?P<op>[-+*|&^])\s*(?P<x>.+)$"), "-+*|&^"),
    ];
    for (pattern, ops) in pats {
        let r = rx(&[&cs(&pattern)], DOTALL);
        if let Some(hit) = r.match_at(rhs, 0) {
            let op = group(rhs, &hit, r.names["op"])[0];
            if ops.contains(op) {
                let other = strip(group(rhs, &hit, r.names["x"])).to_vec();
                if is_group(&other) || fullmatch(r"[\w.]+", &other) {
                    return Some((op, other));
                }
            }
        }
    }
    None
}

fn update(rhs: &[char], local: &[char], kind: &[char]) -> Option<(char, Text)> {
    let mut rhs = strip(rhs).to_vec();
    if let Some(cast) = re(&format!(r"^\(\s*{}\s*\)\s*", st(&escape(kind)))).match_at(&rhs, 0) {
        let rest = rhs[cast[1].unwrap()..].to_vec();
        if is_group(&rest) {
            rhs = rest;
        }
    }
    while is_group(&rhs) {
        rhs = strip(&rhs[1..rhs.len() - 1]).to_vec();
    }
    split(&rhs, local)
}

fn assignment(text: &[char]) -> Option<(Text, Text)> {
    let r = rx(&[&cs(r"(?:(?P<lhs>[^=;{}]+?)\s*=(?!=)\s*(?P<rhs>[^;{}]+);)\Z")], DOTALL);
    let hit = r.match_at(text, 0)?;
    Some((strip(group(text, &hit, r.names["lhs"])).to_vec(), strip(group(text, &hit, r.names["rhs"])).to_vec()))
}

fn once(clean: &[char], part: &View, name: &[char], uses: usize) -> bool {
    let found = word(name).find_all(&clean[part.opening..part.end]).len();
    found == uses + 1 && declared(&clean[part.opening..part.end], name).is_some()
}

fn sites(source: &[char], name: &[char]) -> Option<Vec<Edits>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let function = &clean[part.opening..part.end];
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize) {
        None => return None,
        Some(None) => return Some(vec![]),
        Some(Some(p)) => p,
    };
    if pairs.is_empty() {
        return Some(vec![]);
    }
    let sorted: BTreeMap<usize, usize> = pairs.into_iter().collect();
    let typed = rx(&[&cs(&format!(r"^(?:M2C_FIELD\(.+,\s*(?P<field>{SCALAR})\s*\*\s*,\s*-?\w+\)|\*\s*\(\s*(?P<deref>{SCALAR})\s*\*\s*\).+)$"))], DOTALL);
    let mut out: Vec<Edits> = vec![];
    for (&block_open, &block_close) in &sorted {
        let units = statements(clean, block_open as isize + 1, block_close as isize)?;
        for index in 0..units.len().saturating_sub(1) {
            let (start, end) = units[index];
            let Some((local, place)) = assignment(strip(&source[start..end])) else { continue };
            if !fullmatch(IDENT, &local) {
                continue;
            }
            let kind: Option<Text> = match typed.match_at(&place, 0) {
                Some(t) => {
                    let (kf, kd) = (typed.names["field"], typed.names["deref"]);
                    let pick = |k: usize| match (t[2 * k], t[2 * k + 1]) { (Some(a), Some(b)) => Some(place[a..b].to_vec()), _ => None };
                    // `typed['field'] or typed['deref']`
                    match pick(kf) { Some(f) if !f.is_empty() => Some(f), _ => pick(kd) }
                }
                None => {
                    if fullmatch(IDENT, &place) && declared(function, &place).is_none() { declared(clean, &place) } else { None }
                }
            };
            let Some(kind) = kind.filter(|k| !k.is_empty()) else { continue };
            if place.windows(8).any(|w| *w == cs("volatile")[..]) || !pure(&place) || word(&local).search(&place, 0).is_some() || declared(function, &local).as_ref() != Some(&kind) {
                continue;
            }
            let Some((target, rhs)) = assignment(strip(&source[units[index + 1].0..units[index + 1].1])) else { continue };
            if !pure(&rhs) {
                continue;
            }
            let reads = word(&local).find_all(&rhs).len();
            if !once(clean, &part, &local, reads + 1) {
                continue;
            }
            let Some((op, other)) = update(&rhs, &local, &kind) else { continue };
            let value: Text = if place.first() == Some(&'*') { [cs("("), place.clone(), cs(")")].concat() } else { place.clone() };
            let replaced = sub(&word(&local), &other, &value);
            let text = cs(&format!("{} {op}= {};", st(&place), st(&replaced)));
            let first = (start, units[index + 1].1);
            if target == place {
                out.push(vec![(first.0, first.1, text)]);
                continue;
            }
            if index + 3 >= units.len() || declared(function, &target).as_ref() != Some(&kind) {
                continue;
            }
            let (store_start, store_end) = units[index + 2];
            if assignment(strip(&source[store_start..store_end])) != Some((place.clone(), target.clone())) {
                continue;
            }
            let test_start = units[index + 3].0;
            let Some(head) = re(r"\s*if\s*\(").match_at(&clean[test_start..], 0) else { continue };
            let opening = test_start + head[1].unwrap() - 1;
            let closing = match close_paren(clean, opening) {
                Some(c) if c != 0 => c,
                _ => continue,
            };
            let tests = finditer(&word(&target), clean, opening, closing);
            if tests.is_empty() || !once(clean, &part, &target, tests.len() + 2) || !pure(&clean[opening..closing]) {
                continue;
            }
            let mut edits: Edits = vec![(first.0, store_end, text)];
            edits.extend(tests.iter().map(|m| (m[0].unwrap(), m[1].unwrap(), value.clone())));
            out.push(edits);
        }
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let sites = sites(source, name)?;
    if sites.is_empty() {
        return Some(vec![]);
    }
    let mut choices: Vec<Edits> = vec![sites.iter().flatten().cloned().collect()];
    if sites.len() > 1 {
        choices.extend(sites.iter().cloned());
    }
    let (mut result, mut seen): (Vec<(Text, Text)>, Vec<Text>) = (vec![], vec![source.to_vec()]);
    for edits in choices.iter().take(LIMIT) {
        let text = edit(source, edits);
        if !seen.contains(&text) {
            seen.push(text.clone());
            result.push((cs(FAMILY), text));
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "loaded_value_compound.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
