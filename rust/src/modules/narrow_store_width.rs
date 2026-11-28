//! narrow_store_width.py: a word store of a value m2c narrowed, written as the narrow store the target has.
//! `variants` answers `None` ("ni") where Python's `int(text, 0)` raises (a leading-zero decimal such as `010`) or a
//! number does not fit an `i128`.
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{digit_value, finditer, group, py_int, re, span, Edit};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "narrow_store_width";
const FAMILY_HOLD: &str = "narrow_roundtrip_hold";
const LIMIT: usize = 12;

/// `int(text, 0)` for an optionally negative hex or decimal literal.
fn int0(t: &[char]) -> Option<i128> {
    let (neg, t) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    let v = if t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') { py_int(t, 16)? } else {
        if t.len() > 1 && digit_value(t[0]) == Some(0) && t.iter().any(|&c| digit_value(c) != Some(0)) { return None; }
        py_int(t, 10)?
    };
    Some(if neg { -v } else { v })
}

fn cast(n: &[char]) -> (&'static str, &'static str) {
    match n.iter().collect::<String>().as_str() {
        "s16" => ("sh", "s16"),
        "u16" => ("sh", "u16"),
        "s8" => ("sb", "s8"),
        _ => ("sb", "u8"),
    }
}

fn statement_end(clean: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in start..clean.len() {
        let c = clean[i];
        depth += "([{".contains(c) as i64 - ")]}".contains(c) as i64;
        if c == ';' && depth == 0 { return Some(i); }
        if depth < 0 { return None; }
    }
    None
}

const STORE_HEAD: &str = r"\*\s*\(\(\s*(?P<wide>[su]32|int|unsigned(?:\s+int)?)\s*\*\s*\)\s*\(\(\(\s*char\s*\*\s*\)\s*(?P<base>[A-Za-z_]\w*)\s*\)\s*\+\s*(?P<offset>0[xX][0-9a-fA-F]+|\d+)\s*\)\s*\)\s*=\s*";

fn holds(part: &View, stores: &[(String, i128)], asm: &[char]) -> Option<Vec<Edit>> {
    if re(r"\bsra\s+\$\w+\s*,\s*\$\w+\s*,\s*(?:0x10|16)\b|\bseh\b|\bseb\b").search(asm, 0).is_some() { return Some(vec![]); }
    let hold = re(r"(?P<v>[A-Za-z_]\w*)\s*=\s*\(\s*(?P<n>[su](?:8|16))\s*\)\s*\(\s*\(\s*s32\s*\)\s*(?P<e>[^;]+?)\s*\)\s*;\s*\*\s*\(\(\s*(?P=n)\s*\*\s*\)\s*\(\(\(\s*char\s*\*\s*\)\s*(?P<base>[A-Za-z_]\w*)\s*\)\s*\+\s*(?P<offset>0[xX][0-9a-fA-F]+|\d+)\s*\)\s*\)\s*=\s*\(\s*(?P=n)\s*\)\s*\(\s*\(\s*s32\s*\)\s*(?P=e)\s*\)\s*;");
    let (gv, gn, ge, gb, go) = (hold.names["v"], hold.names["n"], hold.names["e"], hold.names["base"], hold.names["offset"]);
    let mut out = vec![];
    for hit in finditer(&hold, &part.clean, part.opening, part.end) {
        let c = &part.clean;
        let n = group(c, &hit, gn);
        let off = int0(group(c, &hit, go))?;
        if !stores.contains(&(cast(n).0.to_string(), off)) { continue; }
        let s = |k: usize| -> String { group(c, &hit, k).iter().collect() };
        let text = format!("{} = (s32) {};\n*(({} *) (((char *) {}) + {})) = {};", s(gv), s(ge), s(gn), s(gb), s(go), s(gv));
        let (a, b) = span(&hit, 0);
        out.push((a, b, cs(&text)));
    }
    Some(out)
}

/// `variants(source, name, asm='')`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let part = view(source, name);
    let mut stores: Vec<(String, i128)> = vec![];
    for m in finditer(&re(r"\b(sh|sb)\s+\$\w+\s*,\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))\("), asm, 0, asm.len()) {
        let item = (group(asm, &m, 1).iter().collect::<String>(), int0(group(asm, &m, 2))?);
        if !stores.contains(&item) { stores.push(item); }
    }
    let Some(part) = part else { return Some(vec![]) };
    if stores.is_empty() { return Some(vec![]); }
    let c = &part.clean;
    let store = re(&format!(r"{STORE_HEAD}\(\s*(?P<narrow>[su](?:8|16))\s*\)\s*"));
    let (gw, gnarrow, goff) = (store.names["wide"], store.names["narrow"], store.names["offset"]);
    let mut sites: Vec<Vec<Edit>> = vec![];
    for hit in finditer(&store, c, part.opening, part.end) {
        let (mnemonic, narrow) = cast(group(c, &hit, gnarrow));
        let off = int0(group(c, &hit, goff))?;
        if !stores.contains(&(mnemonic.to_string(), off)) { continue; }
        let (hs, he) = span(&hit, 0);
        if statement_end(c, he).is_none() { continue; }
        let (ws, we) = span(&hit, gw);
        let (ns, _) = span(&hit, gnarrow);
        sites.push(vec![(ws, we, cs(narrow)), (ns - 1, he, vec![])]);
        let _ = hs;
        if sites.len() >= LIMIT { break; }
    }
    let mut out: Vec<(String, Text)> = sites.iter().map(|one| (FAMILY.to_string(), edit(source, one))).collect();
    let constant = re(&format!(r"{STORE_HEAD}(?P<value>0[xX][0-9a-fA-F]+|\d+)[uU]?\s*;"));
    let (cw, cv, co) = (constant.names["wide"], constant.names["value"], constant.names["offset"]);
    let mut constants: Vec<(String, Text)> = vec![];
    for hit in finditer(&constant, c, part.opening, part.end) {
        let value = int0(group(c, &hit, cv))?;
        let offset = int0(group(c, &hit, co))?;
        for (mnemonic, narrow, limit) in [("sb", "u8", 0xFFi128), ("sh", "u16", 0xFFFF)] {
            if stores.contains(&(mnemonic.to_string(), offset)) && value <= limit {
                let (ws, we) = span(&hit, cw);
                constants.push((FAMILY.to_string(), edit(source, &[(ws, we, cs(narrow))])));
            }
        }
        if constants.len() >= LIMIT { break; }
    }
    out.extend(constants);
    let all_sites: Vec<Edit> = sites.iter().flatten().cloned().collect();
    if sites.len() > 1 { out.push((FAMILY.to_string(), edit(source, &all_sites))); }
    let hs = holds(&part, &stores, asm)?;
    for one in hs.iter().take(LIMIT) { out.push((FAMILY_HOLD.to_string(), edit(source, &[one.clone()]))); }
    if !hs.is_empty() {
        let mut edits: Vec<Edit> = hs.iter().take(LIMIT).cloned().collect();
        edits.extend(all_sites);
        out.push((FAMILY_HOLD.to_string(), edit(source, &edits)));
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for item in out { if !uniq.contains(&item) { uniq.push(item); } }
    Some(uniq)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_store_width.variants" => match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".into()),
        },
        _ => None,
    }
}
