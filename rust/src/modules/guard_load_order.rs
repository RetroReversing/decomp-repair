//! guard_load_order.py: use measured load order to schedule independent reads in a comma guard.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `(kind, target, candidate)` triples as the Python takes
//! them. Complete; a value Python's `int(...)` rejects (an offset spelled with a leading zero) is handed back (`Err`, `ni`).
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, rstrip, slice};
use super::pointer_pair_repairs::qualified_types;
use super::wave21a_util::{encode, joined};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "guard_load_order";

#[derive(Debug)]
pub struct Bail;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn idents(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `int(text, 0)` for `0x[0-9a-f]+` or `[0-9]+`: Python rejects a decimal with a leading zero and a nonzero value.
fn int_base0(t: &[char]) -> Result<i128, Bail> {
    if t.len() >= 2 && t[0] == '0' && t[1] == 'x' {
        return super::pattern_repairs::py_int(&t[2..], 16).ok_or(Bail);
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return Err(Bail);
    }
    super::pattern_repairs::py_int(t, 10).ok_or(Bail)
}

/// `_indices(instructions, op, offset)`.
fn indices(rows: &[&[char]], op: &str, offset: i128) -> Result<Vec<usize>, Bail> {
    let rx = re(&format!(r"{op} \$\w+, (0x[0-9a-f]+|[0-9]+)\(\$\w+\)\Z"));
    let mut out = vec![];
    for (i, text) in rows.iter().enumerate() {
        if let Some(m) = rx.match_at(text, 0) {
            if int_base0(group(text, &m, 1))? == offset {
                out.push(i);
            }
        }
    }
    Ok(out)
}

fn witness(rows: &[[Text; 3]], ptr: i128, x: i128, byte: i128) -> Result<bool, Bail> {
    let col1: Vec<&[char]> = rows.iter().map(|r| r[1].as_slice()).collect();
    for i in indices(&col1, "lw", ptr)? {
        let target: Vec<&[char]> = rows[i..(i + 6).min(rows.len())].iter().map(|r| r[1].as_slice()).collect();
        let candidate: Vec<&[char]> = rows[i.saturating_sub(4)..(i + 6).min(rows.len())].iter().map(|r| r[2].as_slice()).collect();
        let x_load = indices(&target, "lwc1", x)?;
        let byte_load = indices(&target, "lb", byte)?;
        let old_x = indices(&candidate, "lwc1", x)?;
        let old_ptr = indices(&candidate, "lw", ptr)?;
        if !x_load.is_empty() && !byte_load.is_empty() && !old_x.is_empty() && !old_ptr.is_empty() && old_x[0] < old_ptr[0] {
            return Ok(true);
        }
    }
    Ok(false)
}

fn chain() -> crate::pyre::Regex {
    let p = format!(
        r"
    (?P<x>(?P<array>{IDENT})\[0\]\s*=\s*
      \*\(\(f32\s*\*\)\s*\(\(\(char\s*\*\)\s*
      (?P<helper>{IDENT})\((?P<slot>{IDENT})\)\)\s*\+\s*(?P<xoff>{NUMBER})\)\)),
    \s*(?P<field>(?P<result>{IDENT})\s*=\s*
      \(\(\*\(\(s8\s*\*\)\s*\(\(\(char\s*\*\)\s*
      \(\*\(\(void\s*\*\*\)\s*\(\(\(char\s*\*\)\s*(?P<base>{IDENT})\)
      \s*\+\s*(?P<ptr_off>{NUMBER})\)\)\)\)\s*\+\s*(?P<byte_off>{NUMBER})\)\)\)
      \s*\*\s*{NUMBER}\)\s*\+\s*\(\(char\s*\*\)\s*\(&(?P<table>{IDENT})\)\)),
    \s*(?P<z>(?P=array)\[2\]\s*=\s*0),
    \s*(?P<y>(?P=array)\[1\]\s*=\s*
      \*\(\(f32\s*\*\)\s*\(\(\(char\s*\*\)\s*\(\*(?P=slot)\)\)
      \s*\+\s*(?P<yoff>{NUMBER})\)\))(?=\s*,)
"
    );
    let compact: String = p.chars().filter(|c| !c.is_whitespace()).collect();
    re(&compact)
}

pub fn variants(source: &[char], name: &[char], rows: &dyn Fn() -> Result<Vec<[Text; 3]>, Bail>, header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let body = part.body();
    if re(r"\b(?:asm|__asm|__asm__)\b").search(body, 0).is_some() {
        return Ok(vec![]);
    }
    let context = joined(&blank(header), &part.clean);
    let q = qualified_types(&context);
    if q.contains(&cs("s8")) || q.contains(&cs("f32")) {
        return Ok(vec![]);
    }
    // `{'s8', 'f32'} & qualified_types(context)`
    let mut macro_text: Text = vec![];
    {
        let mut i = 0;
        while i < context.len() {
            if context[i] == '\\' && context.get(i + 1) == Some(&'\n') {
                macro_text.push(' ');
                i += 2;
            } else {
                macro_text.push(context[i]);
                i += 1;
            }
        }
    }
    let macros: Vec<BTreeSet<Text>> = finditer(&re_m(r"^[ \t]*#\s*(?:define|undef)\s+([^\n]+)"), &macro_text, 0, macro_text.len())
        .iter()
        .map(|m| idents(group(&macro_text, m, 1)))
        .collect();
    let mut guards: Vec<(usize, usize)> = vec![];
    for m in re(r"\bif\s*\(").find_all(body) {
        let opening = part.opening + m[1].unwrap();
        if let Some(end) = close_paren(&part.clean, opening) {
            guards.push((opening, end));
        }
    }
    let rx = chain();
    let g = |hit: &[Option<usize>], n: &str| -> Text { group(&part.clean, hit, rx.names[n]).to_vec() };
    let mut out = vec![];
    let mut rows_cache: Option<Vec<[Text; 3]>> = None;
    for hit in finditer(&rx, &part.clean, part.opening + 1, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let (array, helper, slot, result, base, table) = (g(&hit, "array"), g(&hit, "helper"), g(&hit, "slot"), g(&hit, "result"), g(&hit, "base"), g(&hit, "table"));
        let Some(enclosing) = guards.iter().find(|&&(s, e)| s < hs && he < e).map(|x| x.0) else { continue };
        let mut groups: Vec<usize> = vec![];
        for (k, &c) in part.clean[enclosing..hs].iter().enumerate() {
            if c == '(' {
                groups.push(enclosing + k);
            } else if c == ')' {
                groups.pop().ok_or(Bail)?;
            }
        }
        let Some(&last) = groups.last() else { continue };
        let lead = rstrip(&part.clean[enclosing..last]);
        if !(lead.ends_with(&['(']) || lead.ends_with(&['&', '&']) || lead.ends_with(&['|', '|'])) {
            continue;
        }
        let mut names: BTreeSet<Text> = BTreeSet::new();
        for n in [&array, &helper, &slot, &result, &base, &table] {
            names.insert(n.clone());
        }
        if names.len() != 6 {
            continue;
        }
        let mut with = names.clone();
        with.insert(cs("s8"));
        with.insert(cs("f32"));
        if macros.iter().any(|m| with.intersection(m).next().is_some()) {
            continue;
        }
        let helper_re = re(&format!(
            r"\bvoid\s*\*\s*{}\s*\(\s*void\s*\*\*\s*({IDENT})\s*\)\s*\{{\s*return\s+\*\1\s*;\s*\}}",
            esc(&helper)
        ));
        if helper_re.search(&part.clean[..part.opening], 0).is_none() {
            continue;
        }
        let prefix = slice(&part.clean, part.opening + 1, hs);
        let (ea, es, er, eb) = (esc(&array), esc(&slot), esc(&result), esc(&base));
        if re(&format!(r"\b{ea}\b")).find_all(prefix).len() != 1 || re(&format!(r"\bf32\s+{ea}\s*\[\s*3\s*\]\s*;")).search(prefix, 0).is_none() {
            continue;
        }
        if re(&format!(r"\bvoid\s*\*\*\s*{es}\s*;")).search(prefix, 0).is_none() {
            continue;
        }
        if re(&format!(r"\bvoid\s*\*\s*{er}\s*;")).search(prefix, 0).is_none()
            || re(&format!(r"(?<!&)\&(?!&)\s*\(*\s*{er}\b")).search(body, 0).is_some()
        {
            continue;
        }
        let sig_start = (0..=part.opening.saturating_sub(name.len())).rev().find(|&i| i + name.len() <= part.opening && part.clean[i..].starts_with(name));
        let signature: &[char] = match sig_start {
            Some(i) => &part.clean[i..part.opening],
            None => &[],
        };
        if re(&format!(r"\bvoid\s*\*\s*{eb}\s*(?:,|\))")).search(signature, 0).is_none() {
            continue;
        }
        if source.get(hs..he) != part.clean.get(hs..he) {
            continue;
        }
        if rows_cache.is_none() {
            rows_cache = Some(rows()?);
        }
        let offs = ["ptr_off", "xoff", "byte_off"].map(|k| integer(&g(&hit, k)));
        let (Some(ptr), Some(x), Some(byte)) = (offs[0], offs[1], offs[2]) else { return Err(Bail) };
        if !witness(rows_cache.as_ref().unwrap(), ptr, x, byte)? {
            continue;
        }
        let mut replacement: Text = vec![];
        for (k, key) in ["field", "x", "y", "z"].iter().enumerate() {
            if k > 0 {
                replacement.extend(cs(", "));
            }
            replacement.extend(g(&hit, key));
        }
        out.push((FAMILY, edit(source, &[(hs, he, replacement)])));
    }
    out.truncate(2);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "guard_load_order.variants" => {
            if a.len() < 3 || a.len() > 4 || a[0] == "none" || a[1] == "none" || a[2] == "none" || !a[2].starts_with('[') || (a.len() == 4 && a[3] == "none") {
                return Some("ni".into());
            }
            let header = if a.len() == 4 { text(a[3]) } else { vec![] };
            let rows = || -> Result<Vec<[Text; 3]>, Bail> {
                let mut out = vec![];
                for item in items(a[2]) {
                    if !item.starts_with('[') {
                        return Err(Bail);
                    }
                    let parts = items(item);
                    if parts.len() != 3 || parts.iter().any(|p| *p == "none" || p.starts_with('[')) {
                        return Err(Bail);
                    }
                    out.push([text(parts[0]), text(parts[1]), text(parts[2])]);
                }
                Ok(out)
            };
            Some(match variants(&text(a[0]), &text(a[1]), &rows, &header) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
