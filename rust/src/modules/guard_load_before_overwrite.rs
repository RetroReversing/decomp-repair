//! guard_load_before_overwrite.py: a guard's load taken before the store that overwrites a just-incremented field.
use super::csource::{find_char, sub};
use super::integer_repair_support::view;
use super::pattern_repairs::{close_paren, finditer, group, lstrip, re, re_m, rstrip, slice, span};
use super::wave5_l_util::*;
use super::cs;

const FAMILY: &str = "guard_load_before_overwrite";
const LIMIT: usize = 6;
const CONSTANT: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*|NULL";

fn squash(t: &[char]) -> Text {
    sub(&re(r"\s+"), t, &[])
}

fn strip(t: &[char]) -> &[char] {
    rstrip(lstrip(t))
}

/// `_base(access, member)`.
fn base(access: &[char], member: &[char]) -> Text {
    let sq = squash(access);
    let mut t: &[char] = &sq[..sq.len().saturating_sub(member.len())];
    while t.last() == Some(&'.') {
        t = &t[..t.len() - 1];
    }
    if t.ends_with(&['-', '>']) {
        t = &t[..t.len() - 2];
    }
    t.to_vec()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let store_re = re_m(&format!(
        r"^([ \t]*)([^;{{}}=\n]+?(?:->|\.)\s*([A-Za-z_]\w*))\s*=\s*(?:{CONSTANT})\s*;[ \t]*\n(?=[ \t]*if\s*\()"));
    let guard_re = re(&format!(
        r"(?s)\s*(!\s*)?(.+(?:->|\.)\s*([A-Za-z_]\w*))\s*(?:(?:==|!=|<=|>=|<|>)\s*(?:{CONSTANT})\s*)?\Z"));
    let bad = re(r"\+\+|--|&&|\|\||[=,]");
    let mut found = vec![];
    for store in finditer(&store_re, clean, part.opening, part.end) {
        let s0 = store[0].unwrap();
        let indent = group(clean, &store, 1);
        let target = strip(group(clean, &store, 2));
        let member = group(clean, &store, 3);
        let earlier = squash(slice(clean, part.opening, s0));
        let written = esc(&squash(target));
        if re(&format!(r"{written}(?:\+\+|--|[-+]?=(?!=))|(?:\+\+|--){written}")).search(&earlier, 0).is_none() {
            continue;
        }
        let paren = find_char(clean, '(', store[1].unwrap());
        if paren < 0 {
            continue;
        }
        let paren = paren as usize;
        let stop = match close_paren(clean, paren) {
            Some(s) if s != 0 => s,
            _ => continue,
        };
        let inner = slice(clean, paren + 1, stop - 1);
        let Some(guard) = guard_re.match_at(inner, 0) else { continue };
        let load = strip(group(inner, &guard, 2));
        let other = group(inner, &guard, 3);
        let load_dots: Text = {
            let mut o = vec![];
            let mut i = 0;
            while i < load.len() {
                if load[i] == '-' && load.get(i + 1) == Some(&'>') {
                    o.push('.');
                    i += 2;
                } else {
                    o.push(load[i]);
                    i += 1;
                }
            }
            o
        };
        if other == member || base(group(inner, &guard, 2), other) != base(group(clean, &store, 2), member) || bad.search(&load_dots, 0).is_some() {
            continue;
        }
        let mut number = 0;
        while re(&format!(r"\bguard_value{number}\b")).search(clean, 0).is_some() {
            number += 1;
        }
        let local = cs(&format!("guard_value{number}"));
        let lo = paren + 1 + span(&guard, 2).0;
        let hi = lo + rstrip(group(inner, &guard, 2)).len();
        let mut changed: Text = source[..s0].to_vec();
        changed.extend_from_slice(indent);
        changed.extend_from_slice(&local);
        changed.extend(cs(" = (int) "));
        changed.extend_from_slice(strip(&source[lo..hi]));
        changed.extend(cs(";\n"));
        changed.extend_from_slice(&source[s0..lo]);
        changed.extend_from_slice(&local);
        changed.extend_from_slice(&source[hi..]);
        let mut out: Text = changed[..part.opening + 1].to_vec();
        out.extend(cs("\n    int "));
        out.extend_from_slice(&local);
        out.push(';');
        out.extend_from_slice(&changed[part.opening + 1..]);
        found.push((FAMILY.to_string(), out));
    }
    found.truncate(LIMIT);
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_load_before_overwrite.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
