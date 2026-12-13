//! row_subscript_repairs.py: a table of fixed-size records addressed by subscript, where m2c added the scaled index to
//! the base. Complete; `None` (`ni`) where Python's `int(x, 0)` of a literal raises (leading zeros) or does not fit
//! 128 bits (keep the Python).
use super::compiler_phase_repairs::fresh;
use super::csource::{blank, find, sub_with};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span};
use super::wave3_m_util::{fullmatch, int0, strip, sub};
use super::{cs, escape};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const FAMILY: &str = "row_subscript";
const ADDRESS_FAMILY: &str = "linear_row_address";
const STAGED_FAMILY: &str = "staged_row_address";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|\d+";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn width(kind: &[char]) -> u128 {
    let last = kind.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).last().map(st).unwrap_or_default();
    match last.as_str() {
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "int" | "f32" => 4,
        _ => 1,
    }
}

/// `int(text, 0)`; `Err`: Python raises, or the value is beyond 128 bits.
fn int_auto(t: &[char]) -> Result<u128, ()> {
    int0(t)?.ok_or(())
}

/// `_row(kind, base, index, size, offset)`.
fn row(kind: &[char], base: &[char], index: &[char], size: u128, offset: u128) -> Text {
    let w = width(kind);
    let (k, b, i) = (st(kind), st(base), st(index));
    if w == 1 || (offset % w == 0 && size % w == 0) {
        cs(&format!("(({k} (*)[{:#x}]) {b})[{i}][{:#x}]", size / w, offset / w))
    } else {
        cs(&format!("*({k} *) &((u8 (*)[{size:#x}]) {b})[{i}][{offset:#x}]"))
    }
}

/// `re.sub(pattern, f, text)` where `f` may fail (Python would raise): `None` then.
fn sub_try(pattern: &crate::pyre::Regex, t: &[char], mut f: impl FnMut(&[char], &[Option<usize>]) -> Result<Text, ()>) -> Option<Text> {
    let failed = Cell::new(false);
    let out = sub_with(pattern, t, |text, m| match f(text, m) {
        Ok(r) => r,
        Err(()) => {
            failed.set(true);
            vec![]
        }
    });
    if failed.get() { None } else { Some(out) }
}

fn replace_all(t: &[char], from: &[char], to: &[char]) -> Text {
    if from.is_empty() {
        return t.to_vec();
    }
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = match slice(&clean, sp.0, sp.1).iter().position(|&c| c == '{') {
        Some(p) => sp.0 + p,
        None => return Some(vec![]),
    };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    let body: Text = slice(source, opening, end).to_vec();
    let mut result: Vec<(String, Text)> = vec![];
    let scale_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({IDENT})\s*\*\s*({NUMBER})\s*;[ \t]*\n"));
    for scale in scale_re.find_all(&body) {
        let (temp, index) = (group(&body, &scale, 1).to_vec(), group(&body, &scale, 2).to_vec());
        let size = int_auto(group(&body, &scale, 3)).ok()?;
        if size < 2 {
            continue;
        }
        let t = esc(&temp);
        let mut text = body.clone();
        let base_pattern = format!(r"\(*\s*({IDENT})\s*\)*");
        let sums = [format!(r"\(\s*{t}\s*\+\s*{base_pattern}\s*\)"), format!(r"\(\s*{base_pattern}\s*\+\s*{t}\s*\)")];
        for pattern in &sums {
            let r = re(&format!(r"M2C_FIELD\(\s*{pattern}\s*,\s*({IDENT}(?:\s+{IDENT})?)\s*\*\s*,\s*({NUMBER})\s*\)"));
            text = sub_try(&r, &text, |tx, m| Ok(row(group(tx, m, 2), group(tx, m, 1), &index, size, int_auto(group(tx, m, 3))?)))?;
        }
        let cast = r"(?:\(\s*[\w ]+\*\s*\)\s*)?";
        let wrapped = format!(r"\(*\s*({IDENT})\s*\)*");
        let forms = [
            format!(r"({IDENT})\s*=\s*{cast}\(*\s*{t}\s*\+\s*{wrapped}\s*;"),
            format!(r"({IDENT})\s*=\s*{cast}\(*\s*({IDENT})\s*\+\s*{t}\s*\)*\s*;"),
            format!(r"({IDENT})\s*=\s*{cast}{wrapped}\s*;\s*\1\s*\+=\s*(?:\(\s*s32\s*\)\s*)?\(*\s*{t}\s*\)*\s*;"),
        ];
        // (start, end, p, base, kind)
        let mut pointers: Vec<(usize, usize, Text, Text, Text)> = vec![];
        for form in &forms {
            for assign in re_m(&format!(r"^[ \t]*{form}[ \t]*\n")).find_all(&text) {
                let p = group(&text, &assign, 1).to_vec();
                let declared = re_m(&format!(r"^[ \t]*((?:unsigned\s+|signed\s+)?{IDENT})\s*\*\s*{}\s*;", esc(&p))).search(&text, 0);
                if let Some(d) = declared {
                    pointers.push((assign[0].unwrap(), assign[1].unwrap(), p, group(&text, &assign, 2).to_vec(), group(&text, &d, 1).to_vec()));
                }
            }
        }
        pointers.sort_by_key(|x| x.0);
        for (astart, aend, p, pbase, kind) in pointers.into_iter().rev() {
            let pe = esc(&p);
            let mut rest: Text = slice(&text, aend, text.len()).to_vec();
            let r1 = re(&format!(r"M2C_FIELD\(\s*{pe}\s*,\s*({IDENT})\s*\*\s*,\s*({NUMBER})\s*\)"));
            rest = sub_try(&r1, &rest, |tx, m| Ok(row(group(tx, m, 1), &pbase, &index, size, int_auto(group(tx, m, 2))?)))?;
            let r2 = re(&format!(r"(?<![\w.>]){pe}\s*\[\s*({NUMBER})\s*\]"));
            rest = sub_try(&r2, &rest, |tx, m| Ok(row(&kind, &pbase, &index, size, int_auto(group(tx, m, 1))?)))?;
            let r3 = re(&format!(r"\*\s*{pe}(?![\w\[])"));
            rest = sub_try(&r3, &rest, |_, _| Ok(row(&kind, &pbase, &index, size, 0)))?;
            if re(&format!(r"(?<![\w.>]){pe}\b")).search(&rest, 0).is_some() {
                continue;
            }
            let mut joined = slice(&text, 0, astart).to_vec();
            joined.extend(rest);
            text = joined;
            text = sub(&re_m(&format!(r"^[ \t]*(?:unsigned\s+|signed\s+)?{IDENT}\s*\*\s*{pe}\s*;[ \t]*\n")), &[], &text, 1);
        }
        if text == body {
            continue;
        }
        let scale_text = slice(&body, scale[0].unwrap(), scale[1].unwrap()).to_vec();
        let declaration = re_m(&format!(r"^[ \t]*[\w ]+?\s+{t}\s*;[ \t]*\n"));
        let removed = replace_all(&text, &scale_text, &[]);
        let stripped = sub(&declaration, &[], &removed, 0);
        if re(&format!(r"(?<![\w.>]){t}\b")).search(&stripped, 0).is_none() {
            // `text.replace(scale, '', 1)`
            if let Some(p) = (0..text.len()).find(|&i| text[i..].starts_with(&scale_text[..])) {
                let mut again = text[..p].to_vec();
                again.extend_from_slice(&text[p + scale_text.len()..]);
                text = again;
            }
            text = sub(&declaration, &[], &text, 1);
        }
        let mut candidate = slice(source, 0, opening).to_vec();
        candidate.extend(text);
        candidate.extend_from_slice(slice(source, end, source.len()));
        if candidate != source && !result.iter().any(|(_, t)| *t == candidate) {
            result.push((FAMILY.to_string(), candidate));
        }
    }
    result.extend(address_variants(source, name));
    result.extend(staged_variants(source, name));
    Some(result)
}

/// `address_variants(source, name)`: an element address as a byte offset from a declared two-dimensional array.
pub fn address_variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut arrays: BTreeMap<Text, Text> = BTreeMap::new();
    let decl = re(&format!(r"\bextern\s+(s32|u32|int)\s+({IDENT})\s*\[\s*(?:{NUMBER})?\s*\]\s*\[\s*(?:{NUMBER})\s*\]\s*;"));
    let head = &clean[..part.opening];
    for d in decl.find_all(head) {
        arrays.insert(group(head, &d, 2).to_vec(), group(head, &d, 1).to_vec());
    }
    if arrays.is_empty() {
        return vec![];
    }
    let assignments = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*((?&)\s*({IDENT}))\s*\["));
    let mut out = vec![];
    for m in finditer(&assignments, clean, part.opening + 1, part.end.saturating_sub(1)) {
        let (dest, base) = (group(clean, &m, 1), group(clean, &m, 3));
        let Some(kind) = arrays.get(base) else { continue };
        let b = esc(base);
        if re(&format!(r"\b{b}\b")).find_all(head).len() != 1 {
            continue;
        }
        if re(&format!(r"\b{IDENT}\s+\**\s*{b}\s*(?=[;=,\[])")).search(part.body(), 0).is_some() {
            continue;
        }
        if re(&format!(r"\b{}\s*\*\s*{}\s*;", esc(kind), esc(dest))).search(part.body(), 0).is_none() {
            continue;
        }
        let Some(row_end) = close(clean, m[1].unwrap() - 1, '[', ']') else { continue };
        let Some(column) = re(r"\s*\[").match_at(slice(clean, row_end, clean.len()), 0) else { continue };
        let col_start = row_end + column[1].unwrap();
        let Some(col_end) = close(clean, col_start - 1, '[', ']') else { continue };
        if re(r"\s*;").match_at(slice(clean, col_end, clean.len()), 0).is_none() {
            continue;
        }
        let r = strip(slice(source, m[1].unwrap(), row_end.saturating_sub(1)));
        let c = strip(slice(source, col_start, col_end.saturating_sub(1)));
        if r.is_empty() || c.is_empty() {
            continue;
        }
        let (k, bs) = (st(kind), st(base));
        let address = format!("({k} *)((char *)&{bs} + (({}) * sizeof({bs}[0]) + ({}) * sizeof({bs}[0][0])))", st(r), st(c));
        let (a0, _) = span(&m, 2);
        out.push((ADDRESS_FAMILY.to_string(), edit(source, &[(a0, col_end, cs(&address))])));
        if out.len() == 4 {
            break;
        }
    }
    out
}

fn byte_field() -> String {
    format!(r"\(\((?P<view>{IDENT})\s*\*\)\s*\(\(\(char\s*\*\)\s*(?P<base>{IDENT})\)\s*\+\s*(?:{NUMBER})\)\)\s*->\s*v")
}

/// `staged_variants(source, name)`.
pub fn staged_variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    if re(r"\bvolatile\b").search(clean, 0).is_some() || re_m(r"^\s*#\s*define").search(clean, 0).is_some() {
        return vec![];
    }
    let prefix = &clean[..part.opening];
    let bf = byte_field();
    let byte_views: BTreeSet<Text> = re(&format!(r"\btypedef\s+struct\s*\{{\s*u8\s+v\s*;\s*\}}\s*({IDENT})\s*;"))
        .find_all(prefix)
        .iter()
        .map(|m| group(prefix, m, 1).to_vec())
        .collect();
    let helper_re = re(&format!(
        r"\b(?:inline\s+static|static\s+inline)\s+u8\s+(?P<fn>{IDENT})\s*\(\s*void\s*\*\s*(?P<arg>{IDENT})\s*\)\s*\{{\s*return\s+{bf}\s*;\s*\}}"
    ));
    let mut helpers: BTreeSet<Text> = BTreeSet::new();
    for h in helper_re.find_all(prefix) {
        let g = |k: &str| group(prefix, &h, helper_re.names[k]).to_vec();
        if byte_views.contains(&g("view")) && g("arg") == g("base") {
            helpers.insert(g("fn"));
        }
    }
    if helpers.is_empty() {
        return vec![];
    }
    let (row_name, col, stride, address) = (
        fresh(source, &[], "__repair_row"),
        fresh(source, &[], "__repair_column"),
        fresh(source, &[], "__repair_row_stride"),
        fresh(source, &[], "__repair_row_base"),
    );
    let tables = re(&format!(r"\bextern\s+(s32|u32|int)\s+({IDENT})\s*\[\s*(?:{NUMBER})?\s*\]\s*\[\s*(?:{NUMBER})\s*\]\s*;")).find_all(prefix);
    let mut out = vec![];
    for table in tables {
        let (kind, base) = (group(prefix, &table, 1), group(prefix, &table, 2));
        let b = esc(base);
        if re(&format!(r"\b{b}\b")).find_all(prefix).len() != 1 {
            continue;
        }
        if re(&format!(r"\b{IDENT}\s+\**\s*{b}\s*(?=[;=,\[])")).search(part.body(), 0).is_some() {
            continue;
        }
        let pattern = re_m(&format!(
            r"^[ \t]*(?P<lhs>[^;{{}}=\n]+?)\s*=\s*(?P<addr>&\s*)?{b}\s*\[\s*(?P<row>{bf})\s*\]\s*\[\s*(?P<col>(?P<helper>{IDENT})\(\s*(?P=base)\s*\))\s*\]\s*;"
        ));
        let mut changes: Vec<(usize, usize, Text)> = vec![];
        for hit in finditer(&pattern, clean, part.opening + 1, part.end.saturating_sub(1)) {
            let g = |k: &str| group(clean, &hit, pattern.names[k]);
            if !byte_views.contains(g("view")) || !helpers.contains(g("helper")) {
                continue;
            }
            let lhs = strip(g("lhs"));
            if fullmatch(&[&cs(IDENT)], 0, lhs).is_none() && fullmatch(&[&cs(&bf)], 0, lhs).is_none() {
                continue;
            }
            let part_of = |k: &str| {
                let (a, z) = span(&hit, pattern.names[k]);
                strip(slice(source, a, z)).to_vec()
            };
            let (row_expr, col_expr) = (st(&part_of("row")), st(&part_of("col")));
            let deref = if hit[2 * pattern.names["addr"]].is_some() { "" } else { "*" };
            let (k, bs, l) = (st(kind), st(base), st(lhs));
            let replacement = format!(
                "{{ unsigned int {row_name}, {col}, {stride}; char *{address};\n{row_name} = {row_expr}; {stride} = {row_name} * sizeof({bs}[0]); {col} = {col_expr};\n{address} = (char *)&{bs} + {stride};\n{l} = {deref}({k} *)({address} + {col} * sizeof({bs}[0][0])); }}"
            );
            changes.push((hit[0].unwrap(), hit[1].unwrap(), cs(&replacement)));
        }
        if (1..=4).contains(&changes.len()) {
            out.push((STAGED_FAMILY.to_string(), edit(source, &changes)));
        }
        if out.len() == 4 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let out = |r: Vec<(String, Text)>| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "row_subscript_repairs.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".to_string(), out)),
        "row_subscript_repairs.address_variants" => Some(out(address_variants(&text(a[0]), &text(a[1])))),
        "row_subscript_repairs.staged_variants" => Some(out(staged_variants(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
