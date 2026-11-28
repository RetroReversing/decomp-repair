//! pointer_relay_copy.py: a pointer relayed through two locals across a branchy value (`V->F = RHS; call(V);` becomes
//! `Q = E; T = RHS; V = Q; V->F = T; call(V);` with the pointer's entry web renamed to `E`). `variants(source, name)`.
use super::csource::{blank, find, strip, sub};
use super::pattern_repairs::{finditer, group, re, slice, slice_from};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "pointer_relay_copy";
const LIMIT: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";
const INTEGER: &str = r"(?:unsigned\s+)?(?:u8|s8|u16|s16|u32|s32|int|long|short|char)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_helper_returns(clean, name)`: the integer return type of a helper defined in the source.
fn helper_returns(clean: &[char], name: &[char]) -> Option<Text> {
    let hit = re(&format!(r"(?:^|[;}}\n])\s*(?:static\s+|inline\s+)*({INTEGER})\s+{}\s*\(", esc(name))).search(clean, 0)?;
    Some(group(clean, &hit, 1).to_vec())
}

/// `_value_type(clean, rhs)`: the cast's type, or the called helper's return type.
fn value_type(clean: &[char], rhs: &[char]) -> Option<Text> {
    if let Some(cast) = re(&format!(r"\s*\(\s*({INTEGER})\s*\)")).match_at(rhs, 0) {
        return Some(group(rhs, &cast, 1).to_vec());
    }
    let call = re(&format!(r"\s*({IDENT})\s*\(")).match_at(rhs, 0)?;
    helper_returns(clean, group(rhs, &call, 1))
}

/// `_branchy(clean, rhs)`: the value has an integer cast or a conditional, itself or in the helper it calls.
fn branchy(clean: &[char], rhs: &[char]) -> bool {
    let marker = re(&format!(r"\(\s*{INTEGER}\s*\)|\?"));
    if marker.search(rhs, 0).is_some() {
        return true;
    }
    let Some(call) = re(&format!(r"\s*({IDENT})\s*\(")).match_at(rhs, 0) else { return false };
    let body = re(&format!(r"{}\s*\([^)]*\)\s*\{{([^}}]*)\}}", esc(group(rhs, &call, 1)))).search(clean, 0);
    match body {
        Some(b) => marker.search(group(clean, &b, 1), 0).is_some(),
        None => false,
    }
}

/// `re.sub(r'\s+', ' ', t)`.
fn collapse(t: &[char]) -> Text {
    sub(&re(r"\s+"), t, &[' '])
}

fn replace_all(t: &[char], from: &str, to: &str) -> Text {
    let (f, r) = (cs(from), cs(to));
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(&f[..]) {
            out.extend_from_slice(&r);
            i += f.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name)`: one child per `V->F = RHS; call(V);` pair whose pointer web can be relayed (at most 4).
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let Some((start, end)) = find(source, name) else { return vec![] };
    let Some(opening) = (start..end.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let statement = re(&format!(
        r"([ \t]*)(?:({IDENT})\s*\(\s*({IDENT})\s*\)|({IDENT}))\s*->\s*({IDENT})\s*=\s*([^;{{}}\n]+);[ \t]*\n([ \t]*{IDENT}\s*\([^;{{}}]*\)\s*;)"
    ));
    let mut result: Vec<Text> = vec![];
    for hit in finditer(&statement, &clean, opening, end) {
        let (hit_start, hit_end) = (hit[0].unwrap(), hit[1].unwrap());
        let var = if hit[6].is_some() { group(&clean, &hit, 3).to_vec() } else { group(&clean, &hit, 4).to_vec() };
        if hit[4].is_some() && helper_returns(&clean, group(&clean, &hit, 2)).is_some() {
            continue;
        }
        let v = esc(&var);
        let call = group(&clean, &hit, 7);
        if re(&format!(r"(?<![\w.>]){v}\b")).search(call, 0).is_none() {
            continue;
        }
        let region = slice(&clean, opening, end);
        let Some(declaration) =
            re(&format!(r"(?:^|[;{{}}\n])[ \t]*((?:struct\s+)?{IDENT}(?:\s*\*)+)\s*{v}\s*;")).search(region, 0)
        else {
            continue;
        };
        let pointer_type = {
            let collapsed = collapse(group(region, &declaration, 1));
            let stripped = strip(&collapsed).to_vec();
            let spaced = sub(&re(r"\s*\*"), &stripped, &cs(" *"));
            replace_all(&spaced, "* *", "**")
        };
        let rhs = group(&clean, &hit, 6);
        if !branchy(&clean, rhs) {
            continue;
        }
        let Some(value_type) = value_type(&clean, rhs) else { continue };
        let before = slice(&clean, opening, hit_start);
        let assigned = re(&format!(r"(?<![\w.>]){v}\s*=(?!=)[^;]*;")).find_all(before).into_iter().last();
        let Some(assigned) = assigned else { continue };
        let first = opening + assigned[0].unwrap();
        let (entry, relay, value) = (format!("{}_entry", st(&var)), format!("{}_relay", st(&var)), format!("{}_value", st(&var)));
        if [&entry, &relay, &value].iter().any(|n| re(&format!(r"\b{}\b", n)).search(&clean, 0).is_some()) {
            continue;
        }
        let head = sub(&re(&format!(r"(?<![\w.>]){v}\b")), slice(source, first, hit_start), &cs(&entry));
        let indent = st(group(&clean, &hit, 1));
        let body = format!(
            "{indent}{relay} = {entry};\n{indent}{value} = {};\n{indent}{} = {relay};\n{indent}{}->{} = {value};\n{}",
            st(strip(rhs)),
            st(&var),
            st(&var),
            st(group(&clean, &hit, 5)),
            st(call)
        );
        let mut text = slice(source, 0, first).to_vec();
        text.extend_from_slice(&head);
        text.extend(cs(&body));
        text.extend_from_slice(slice_from(source, hit_end));
        let cut = opening + declaration[1].unwrap();
        if cut > first {
            continue;
        }
        let insert = cs(&format!(
            "\n  {}{entry};\n  {}{relay};\n  {} {value};",
            st(&pointer_type),
            st(&pointer_type),
            st(&value_type)
        ));
        let mut next = slice(&text, 0, cut).to_vec();
        next.extend(insert);
        next.extend_from_slice(slice_from(&text, cut));
        if next != source && !result.contains(&next) {
            result.push(next);
        }
    }
    result.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "pointer_relay_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
