//! store_address_stage.py: a store's address computed into a local first, and the value's `|` chain associated left.
//! Complete for every argument (the Python never raises).
use super::csource::{blank, find};
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, span, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const LOCAL: &str = "store_address";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const TYPES: [&str; 11] = ["char", "s8", "u8", "s16", "u16", "s32", "u32", "int", "long", "void", "unsigned"];
const LIMIT: usize = 4;

fn g(t: &[char]) -> String { t.iter().collect() }
fn strip(t: &[char]) -> &[char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && py_isspace(t[a]) { a += 1; }
    while b > a && py_isspace(t[b - 1]) { b -= 1; }
    &t[a..b]
}

/// `_python_split(text, '|')`.
fn split(text: &[char]) -> Vec<Text> {
    let (mut parts, mut depth, mut begin) = (vec![], 0i64, 0usize);
    for (at, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        let doubled = text.get(at..at + 2).map_or(false, |w| w == ['|', '|']);
        if c == '|' && depth == 0 && !doubled {
            parts.push(strip(&text[begin..at]).to_vec());
            begin = at + 1;
        }
    }
    parts.push(strip(&text[begin..]).to_vec());
    parts
}

fn unparen(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && close_paren(&t, 0) == Some(t.len()) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

struct Store { start: usize, target_end: usize, addr: Text, off: Text, typ: Text, value_start: usize, value_end: usize, value: Text }

fn stores(clean: &[char], opening: usize, end: usize) -> Vec<Store> {
    let target_re = cs(r"\(\s*([su](?:8|16|32)|int|long)\s*\*\s*\)\s*\((.*)\)");
    let offset_re = cs(&format!(r"\(\s*\(\s*char\s*\*\s*\)\s*(.+?)\s*\)\s*\+\s*({NUMBER})\s*"));
    let eq_re = re(r"\s*=(?!=)\s*");
    let region = slice(clean, opening, end);
    let mut out = vec![];
    for hit in finditer(&re(r"(?<![\w)\]])\*\s*\("), region, 0, region.len()) {
        let start = opening + hit[0].unwrap();
        let paren = opening + hit[1].unwrap() - 1;
        let Some(stop) = close_paren(clean, paren) else { continue };
        let inner_text = strip(slice(clean, paren + 1, stop - 1)).to_vec();
        let Some(target) = fullmatch(&[&target_re], crate::pyre::DOTALL, &inner_text) else { continue };
        let inner = strip(group(&inner_text, &target, 2)).to_vec();
        let offset = fullmatch(&[&offset_re], crate::pyre::DOTALL, &inner);
        let eq = eq_re.match_at(slice(clean, stop, end), 0);
        let (Some(offset), Some(eq)) = (offset, eq) else { continue };
        let value_start = stop + eq[1].unwrap();
        let Some(semicolon) = (value_start..end.min(clean.len())).find(|&i| clean[i] == ';') else { continue };
        if clean[value_start..semicolon].contains(&'{') { continue; }
        out.push(Store { start, target_end: stop, addr: group(&inner, &offset, 1).to_vec(), off: group(&inner, &offset, 2).to_vec(),
            typ: group(&inner_text, &target, 1).to_vec(), value_start, value_end: semicolon, value: strip(&clean[value_start..semicolon]).to_vec() });
    }
    out
}

/// `left_associate(value)`.
pub fn left_associate(value: &[char]) -> Option<Text> {
    let v = strip(value);
    let cast = super::rx(&[&cs(r"(\(\s*[su](?:8|16|32)\s*\)\s*)?(.*)")], crate::pyre::DOTALL).match_at(v, 0)?;
    let inner = unparen(group(v, &cast, 2));
    let first = split(&inner);
    if first.len() != 2 { return None; }
    let rest = split(&unparen(&first[1]));
    if rest.len() < 2 { return None; }
    let mut chain = first[0].clone();
    for part in &rest {
        let mut c = vec!['('];
        c.extend(&chain);
        c.extend(cs(" | "));
        c.extend(part);
        c.push(')');
        chain = c;
    }
    let mut out: Text = if cast[2].is_some() { group(v, &cast, 1).to_vec() } else { vec![] };
    out.extend(chain);
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = close(&clean, opening, '{', '}').unwrap_or(sp.1);
    if re_m(r"\b(?:asm|__asm__)\b|^\s*#").search(slice(&clean, opening, end), 0).is_some()
        || re(&format!(r"\b{LOCAL}\b")).search(source, 0).is_some() { return vec![]; }
    let region = slice(source, opening, end);
    let Some(decl) = re_m(r"^([ \t]*)[A-Za-z_][\w ]*[ \t]+\**[ \t]*\w+[ \t]*;[ \t]*\n").search(region, 0) else { return vec![] };
    let mut dtext = group(region, &decl, 1).to_vec();
    dtext.extend(cs(&format!("u8 *{LOCAL};\n")));
    let declare: Edit = (opening + decl[1].unwrap(), opening + decl[1].unwrap(), dtext);
    let mut result: Vec<(Text, Text)> = vec![];
    let family = cs("store_address_stage");
    let ident = re(IDENT);
    let assigns = |n: &str| re(&format!(r"(?<![\w.>]){}\s*(?:=(?!=)|\+\+|--|[-+*/%&|^]=)", g(&escape(&cs(n)))));
    for store in stores(&clean, opening, end) {
        let names: BTreeSet<String> = ident.find_all(&store.addr).iter().map(|m| g(group(&store.addr, m, 0))).filter(|n| !TYPES.contains(&n.as_str())).collect();
        if names.len() < 2 || !store.addr.iter().any(|&c| c == '*' || c == '+') { continue; }
        let (mut depth, mut at) = (0i64, store.start);
        while at > opening {
            at -= 1;
            depth += (clean[at] == '}') as i64 - (clean[at] == '{') as i64;
            if depth < 0 { break; }
        }
        let after = slice(&clean, store.value_end + 1, clean.len());
        let first_after = after.iter().find(|&&c| !py_isspace(c));
        if depth >= 0 || first_after != Some(&'}') { continue; }
        let earlier = slice(&clean, at + 1, store.start);
        if !earlier.contains(&';') || names.iter().any(|n| assigns(n).search(earlier, 0).is_some()) { continue; }
        let line = source[at.min(source.len())..].iter().position(|&c| c == '\n').map_or(0, |p| p + at + 1);
        let indent: Text = source[line.min(source.len())..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut st = indent;
        st.extend(cs(&format!("{LOCAL} = (u8 *) ")));
        st.extend(&store.addr);
        st.extend(cs(";\n"));
        let stage: Edit = (line, line, st);
        let target: Edit = (store.start, store.target_end, cs(&format!("*(({} *) ({LOCAL} + {}))", g(&store.typ), g(&store.off))));
        result.push((family.clone(), edit(source, &[stage.clone(), target.clone(), declare.clone()])));
        if let Some(associated) = left_associate(&store.value) {
            if !associated.is_empty() {
                result.push((family.clone(), edit(source, &[stage, target, (store.value_start, store.value_end, associated), declare.clone()])));
            }
        }
    }
    let _ = span;
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_address_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "store_address_stage.left_associate" => Some(opt(left_associate(&text(a[0])), |t| s(&t))),
        _ => None,
    }
}
