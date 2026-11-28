//! fill_extent_locals.py: a stack record cleared by a fill call, whose members m2c declared as separate locals.
//! Complete for every argument; `variants` answers `None` ("ni") where Python raises `ValueError` (`int()` of a
//! leading-zero decimal such as `010`) or a number does not fit an `i128`.
use super::csource::{find_char, rfind_char};
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{digit_value, finditer, group, lstrip, py_int, re, re_m, rstrip, slice, slice_from, span, Edit};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;

const FAMILY_FOLD: &str = "fill_extent_locals";
const FAMILY_HOIST: &str = "global_read_above_fill";
const LIMIT: usize = 8;

fn size_of(t: &[char]) -> Option<usize> {
    let s: String = t.iter().collect();
    Some(match s.as_str() {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" => 2,
        "s32" | "u32" | "f32" | "int" | "M2C_UNK" => 4,
        "s64" | "u64" | "f64" => 8,
        _ => return None,
    })
}

/// `int(text, 0)` for a hex or decimal literal without sign or underscores: `None` where Python raises.
fn int0(t: &[char]) -> Option<i128> {
    if t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') { return py_int(t, 16); }
    if t.len() > 1 && digit_value(t[0]) == Some(0) && t.iter().any(|&c| digit_value(c) != Some(0)) { return None; }
    py_int(t, 10)
}

fn fill_re() -> Regex {
    re(&format!(r"(?<![\w.>])(?P<callee>\w*(?:[Mm]em[Ss]et|[Bb]zero)\w*)\s*\(\s*&?(?P<dest>{IDENT})\s*,(?:\s*-?{NUMBER}\s*,)?\s*(?P<length>{NUMBER})\s*\)\s*;"))
}

fn array_re() -> Regex {
    re_m(r"^[ \t]*(?P<type>u8|s8|char)\s+(?P<name>sp(?P<offset>[0-9A-Fa-f]+))\s*\[\s*(?P<count>0x[0-9A-Fa-f]+|\d+)\s*\]\s*;")
}

fn scalar_re() -> Regex {
    re_m(&format!(r"^[ \t]*(?!return\b|goto\b)(?P<type>{IDENT})(?P<stars>(?:\s+|\s*\*+\s*))(?P<name>sp(?P<offset>[0-9A-Fa-f]+))\s*;[ \t]*\n"))
}

/// `_folds(part)`: `{array name: edits}` in the order the fills are found.
fn folds(part: &View) -> Option<Vec<(Text, Vec<Edit>)>> {
    let clean = &part.clean;
    let ar = array_re();
    let (a_name, a_off, a_count) = (ar.names["name"], ar.names["offset"], ar.names["count"]);
    let mut arrays: Vec<(Text, Vec<Option<usize>>)> = vec![];
    for m in finditer(&ar, clean, part.opening, part.end) {
        let n = group(clean, &m, a_name).to_vec();
        match arrays.iter_mut().find(|(k, _)| *k == n) {
            Some(slot) => slot.1 = m,
            None => arrays.push((n, m)),
        }
    }
    let fr = fill_re();
    let (f_dest, f_len) = (fr.names["dest"], fr.names["length"]);
    let sr = scalar_re();
    let (s_type, s_stars, s_name, s_off) = (sr.names["type"], sr.names["stars"], sr.names["name"], sr.names["offset"]);
    let mut found: Vec<(Text, Vec<Edit>)> = vec![];
    for call in finditer(&fr, clean, part.opening, part.end) {
        let dest = group(clean, &call, f_dest);
        let Some((_, array)) = arrays.iter().find(|(k, _)| k == dest) else { continue };
        if found.iter().any(|(k, _)| k == dest) { continue; }
        let base = py_int(group(clean, array, a_off), 16)? as usize;
        let count = int0(group(clean, array, a_count))?;
        let length_text = group(clean, &call, f_len);
        let mut end = length_text.len();
        while end > 0 && "uUlL".contains(length_text[end - 1]) { end -= 1; }
        let length = int0(&length_text[..end])?;
        if !(count < length && length <= 0x1000) { continue; }
        let length = length as usize;
        let mut second = false;
        for (_, a) in &arrays {
            let o = py_int(group(clean, a, a_off), 16)? as usize;
            if base < o && o < base + length { second = true; break; }
        }
        if second { continue; }
        let (cs_, ce_) = span(array, a_count);
        let mut edits: Option<Vec<Edit>> = Some(vec![(cs_, ce_, cs(&format!("0x{length:X}")))]);
        let mut members = 0;
        for scalar in finditer(&sr, clean, part.opening, part.end) {
            let offset = py_int(group(clean, &scalar, s_off), 16)? as usize;
            let stars = group(clean, &scalar, s_stars).iter().filter(|&&c| c == '*').count();
            let ty = group(clean, &scalar, s_type);
            let size = if stars > 0 { Some(4) } else { size_of(ty) };
            if !(base < offset && offset < base + length) { continue; }
            let Some(size) = size else { edits = None; break };
            if offset + size > base + length { edits = None; break; }
            let tys: String = ty.iter().collect();
            let kind = if stars > 0 { format!("{tys} {}", "*".repeat(stars)) } else { tys };
            let aname: String = dest.iter().collect();
            let member = format!("(*({kind}{})&{aname}[0x{:X}])", if stars > 0 { "*" } else { " *" }, offset - base);
            let (ss, se) = span(&scalar, 0);
            let e = edits.as_mut().unwrap();
            e.push((ss, se, vec![]));
            let name_s: String = escape(group(clean, &scalar, s_name)).iter().collect();
            let uses = re(&format!(r"(?<![\w.>]){name_s}\b"));
            for u in finditer(&uses, clean, se, part.end) {
                let (us, ue) = span(&u, 0);
                e.push((us, ue, cs(&member)));
            }
            members += 1;
        }
        if let Some(e) = edits {
            if members > 0 { found.push((dest.to_vec(), e)); }
        }
    }
    Some(found)
}

/// `_hoists(source, part)`.
fn hoists(source: &[char], part: &View) -> Vec<Text> {
    let clean = &part.clean;
    let mut local_arrays: Vec<Text> = vec![];
    let lr = re_m(&format!(r"^[ \t]*{IDENT}[\s*]+(?P<name>{IDENT})\s*\[[^\]]*\]\s*;"));
    let ln = lr.names["name"];
    for m in lr.find_all(slice(clean, 0, part.end)) { local_arrays.push(group(clean, &m, ln).to_vec()); }
    let fr = fill_re();
    let f_dest = fr.names["dest"];
    let gr = re(&format!(r"(?P<local>{IDENT})\s*=\s*(?P<symbol>D_[0-9A-Fa-f]{{8}})\s*;"));
    let (g_local, g_symbol) = (gr.names["local"], gr.names["symbol"]);
    let mut out = vec![];
    for call in finditer(&fr, clean, part.opening, part.end) {
        let (cstart, cend) = span(&call, 0);
        if !local_arrays.iter().any(|a| a == group(clean, &call, f_dest)) { continue; }
        let before = rstrip(slice(clean, 0, cstart));
        if !matches!(before.last(), Some(';' | '{' | '}')) { continue; }
        let rest = slice_from(clean, cend);
        let at = cend + (rest.len() - lstrip(rest).len());
        let Some(read) = gr.match_at(clean, at) else { continue };
        let local: Text = group(clean, &read, g_local).to_vec();
        let symbol: String = group(clean, &read, g_symbol).iter().collect();
        let l: String = escape(&local).iter().collect();
        let fullmatch = re(r"(?:sp[0-9A-Fa-f]+|D_\w+)\Z").match_at(&local, 0).is_some();
        if fullmatch || re(&format!(r"\b{symbol}\s*\[")).search(clean, 0).is_some() || re(&format!(r"&\s*{l}\b")).search(part.body(), 0).is_some() { continue; }
        if re_m(&format!(r"^[ \t]*(?!return\b|extern\b){IDENT}[\s*]+{l}\s*[;=]")).search(slice(clean, part.opening, part.end), 0).is_none() { continue; }
        let line = (rfind_char(source, '\n', cstart) + 1) as usize;
        let ws = source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').count();
        let indent = &source[line..line + ws];
        let (rs, re_) = span(&read, 0);
        let start = (rfind_char(source, '\n', rs) + 1) as usize;
        let stop = (find_char(source, '\n', re_) + 1) as usize;
        if !super::csource::strip(slice(source, start, rs)).is_empty() || !super::csource::strip(slice(source, re_, stop)).is_empty() || start <= cstart { continue; }
        let mut ins: Text = indent.to_vec();
        ins.extend_from_slice(&source[rs..re_]);
        ins.push('\n');
        out.push(edit(source, &[(line, line, ins), (start, stop, vec![])]));
    }
    out
}

/// `variants(source, name)`; `None` keeps the Python (a `ValueError` there).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() { return Some(vec![]); }
    let found = folds(&part)?;
    let mut out: Vec<(String, Text)> = vec![];
    if !found.is_empty() {
        let all: Vec<Edit> = found.iter().flat_map(|(_, e)| e.iter().cloned()).collect();
        out.push((FAMILY_FOLD.into(), edit(source, &all)));
        if found.len() > 1 {
            for (_, e) in &found { out.push((FAMILY_FOLD.into(), edit(source, e))); }
        }
    }
    for child in hoists(source, &part) { out.push((FAMILY_HOIST.into(), child)); }
    let mut uniq: Vec<(String, Text)> = vec![];
    for item in out { if !uniq.contains(&item) { uniq.push(item); } }
    uniq.truncate(LIMIT);
    Some(uniq)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fill_extent_locals.variants" => match variants(&text(a[0]), &text(a[1])) {
            Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".into()),
        },
        _ => None,
    }
}
