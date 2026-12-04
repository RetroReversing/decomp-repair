//! measured_adjacent_field_stores.py: swap independent adjacent field stores whose target order is reversed.
//! `None` (keep the Python): a non-ASCII character in the assembly rows or an offset that does not fit `i128`
//! (Python's `int` reads Unicode digits and has no limit).
use super::csource::{blank, find};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "measured_adjacent_field_stores";

fn op_size(op: &[char]) -> i128 {
    match op.iter().collect::<String>().as_str() {
        "sb" => 1,
        "sh" => 2,
        _ => 4,
    }
}

/// `TYPES[type]`: the store op and the regex of the typedef it must alias.
fn types(t: &[char]) -> Option<(&'static str, &'static str)> {
    Some(match t.iter().collect::<String>().as_str() {
        "s8" => ("sb", r"(?:signed\s+)?char"),
        "u8" => ("sb", r"unsigned\s+char"),
        "s16" => ("sh", r"(?:signed\s+)?short(?:\s+int)?"),
        "u16" => ("sh", r"unsigned\s+short(?:\s+int)?"),
        "s32" => ("sw", r"(?:signed\s+)?int"),
        "u32" => ("sw", r"unsigned\s+int"),
        _ => return None,
    })
}

fn full(pattern: &str, t: &[char]) -> bool {
    re(&format!(r"(?:{pattern})\Z")).match_at(t, 0).is_some()
}

fn strip(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

/// An `ASM_STORE` fullmatch: `(op, offset text or empty, base)`, and the whole line.
fn store(line: &[char]) -> Option<(Text, Text, Text)> {
    let m = re(r"(sb|sh|sw) (\$\w+), (-?\d+)?\((\$\w+)\)\Z").match_at(line, 0)?;
    let offset = if m[6].is_some() { group(line, &m, 3).to_vec() } else { vec![] };
    Some((group(line, &m, 1).to_vec(), offset, group(line, &m, 4).to_vec()))
}

fn stores(lines: &[Text]) -> Vec<(usize, (Text, Text, Text))> {
    lines.iter().enumerate().filter_map(|(i, l)| store(l).map(|s| (i, s))).collect()
}

fn typedef_aliases(context: &[char], typ: &[char]) -> Vec<Text> {
    let pattern = re(&format!(r"\btypedef\s+([^;{{}}]+?)\s+{}\s*;", escape(typ).iter().collect::<String>()));
    pattern.find_all(context).iter().map(|m| group(context, m, 1).to_vec()).collect()
}

fn int_of(t: &[char]) -> Option<i128> {
    if t.iter().any(|c| !c.is_ascii()) || t.is_empty() { return None; }
    t.iter().collect::<String>().parse::<i128>().ok()
}

/// `variants(source, name, header, rows)`; `rows` are `(tag, target_asm, candidate_asm)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Vec<Text>]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let end = close(&part.clean, part.opening, '{', '}');
    let span_ = find(source, name);
    let (Some(end), Some(span_)) = (end, span_) else { return Some(vec![]) };
    if end == 0 { return Some(vec![]); }
    let region = slice(&part.clean, span_.0, end - 1);
    if re(r"\b(?:volatile|asm|__asm__)\b").search(region, 0).is_some() || re_m(r"^\s*#").search(region, 0).is_some() {
        return Some(vec![]);
    }
    let mut sides: [Vec<Text>; 2] = [vec![], vec![]];
    for (k, side) in [1usize, 2].iter().enumerate() {
        for row in rows {
            let line = &row[*side];
            if !line.is_empty() { sides[k].push(line.clone()); }
        }
    }
    if sides.iter().flatten().any(|l| l.iter().any(|c| !c.is_ascii())) { return None; }
    let target = normalized_integer_lines(&sides[0])?;
    let candidate = normalized_integer_lines(&sides[1])?;
    let (ts, cstores) = (stores(&target), stores(&candidate));
    let mut pairs: Vec<((Text, i128), (Text, i128))> = vec![];
    for w in ts.windows(2) {
        let ((i, f), (j, s)) = (&w[0], &w[1]);
        if *j != i + 1 || f.2 != s.2 { continue; }
        let a = if f.1.is_empty() { 0 } else { int_of(&f.1)? };
        let b = if s.1.is_empty() { 0 } else { int_of(&s.1)? };
        if a < b + op_size(&s.0) && b < a + op_size(&f.0) { continue; }
        let (first_line, second_line) = (&target[*i], &target[*j]);
        let ok = cstores.windows(2).any(|cw| {
            let ((x, _), (y, _)) = (&cw[0], &cw[1]);
            *y == x + 1 && candidate[*x] == *second_line && candidate[*y] == *first_line
        });
        if !ok { continue; }
        pairs.push(((f.0.clone(), a), (s.0.clone(), b)));
    }
    if pairs.is_empty() { return Some(vec![]); }
    let mut joined = header.to_vec();
    joined.push('\n');
    joined.extend_from_slice(source);
    let context = blank(&joined);
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    if re_m(r"^\s*#\s*undef\s+M2C_FIELD\b").search(&context, 0).is_some() { return Some(vec![]); }
    let macro_ = re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s+([^\n]+)").find_all(&context);
    if macro_.len() != 1 { return Some(vec![]); }
    let squeezed: Text = group(&context, &macro_[0], 1).iter().copied().filter(|&c| !py_isspace(c)).collect();
    if squeezed != cs("(*(type_ptr)((s8*)(expr)+(offset)))") { return Some(vec![]); }
    let field = re_m(&format!(r"^([ \t]*)M2C_FIELD\(\s*({IDENT})\s*,\s*(s8|u8|s16|u16|s32|u32)\s*\*\s*,\s*({NUMBER})\s*\)\s*=\s*({IDENT}|{NUMBER})\s*;[ \t]*(?:\n|$)"));
    let clean = &part.clean;
    let mut out: Vec<(Text, Text)> = vec![];
    let limit = end - 1;
    for first in finditer(&field, clean, part.opening + 1, limit) {
        let (f_start, f_end) = span(&first, 0);
        let second = if f_end > limit { None } else { field.match_at(&clean[..limit], f_end) };
        let Some(second) = second else { continue };
        let (s_start, s_end) = span(&second, 0);
        let (f_indent, f_base, f_type, f_off, f_val) = (group(clean, &first, 1), group(clean, &first, 2), group(clean, &first, 3), group(clean, &first, 4), group(clean, &first, 5));
        let (s_indent, s_base, s_type, s_off, s_val) = (group(clean, &second, 1), group(clean, &second, 2), group(clean, &second, 3), group(clean, &second, 4), group(clean, &second, 5));
        if f_indent != s_indent || f_base != s_base { continue; }
        let before = rstrip(slice(clean, part.opening + 1, f_start));
        if let Some(&c) = before.last() {
            if !matches!(c, ';' | '{' | '}') { continue; }
        }
        let a = (cs(types(f_type).unwrap().0), integer(f_off)?);
        let bb = (cs(types(s_type).unwrap().0), integer(s_off)?);
        if !pairs.iter().any(|p| p.0 == bb && p.1 == a) { continue; }
        let mut used: BTreeSet<Text> = BTreeSet::new();
        for u in [f_base, f_type, s_type, f_val, s_val] { used.insert(u.to_vec()); }
        for u in ["s8", "void", "int"] { used.insert(cs(u)); }
        if macros.intersection(&used).next().is_some() { continue; }
        let mut valid = true;
        let mut typs: BTreeSet<Text> = BTreeSet::new();
        typs.insert(f_type.to_vec());
        typs.insert(s_type.to_vec());
        typs.insert(cs("s8"));
        for typ in &typs {
            let expected = types(typ).unwrap().1;
            let aliases = typedef_aliases(&context, typ);
            if aliases.len() != 1 || !full(expected, strip(&aliases[0])) { valid = false; break; }
        }
        if !valid { continue; }
        let base = escape(f_base).iter().collect::<String>();
        let function = slice(clean, span_.0, part.opening);
        let local = slice(clean, part.opening + 1, f_start);
        let body = slice(clean, part.opening + 1, end - 1);
        if re(&format!(r"(?:\(|,)\s*void\s*\*\s*{base}\s*[,)]")).search(function, 0).is_none()
            && re_m(&format!(r"^\s*void\s*\*\s*{base}\s*;")).search(local, 0).is_none()
        {
            continue;
        }
        if re(&format!(r"(?<!&)\&\s*\(*\s*{base}\b")).search(body, 0).is_some() { continue; }
        for value in [f_val, s_val] {
            if full(NUMBER, value) { continue; }
            let v = escape(value).iter().collect::<String>();
            let scalar = format!(r"(s32|u32|int|unsigned\s+int)\s+{v}");
            let declared = re(&format!(r"(?:\(|,)\s*{scalar}\s*[,)]")).search(function, 0).map(|m| (function, m))
                .or_else(|| re_m(&format!(r"^\s*{scalar}\s*;")).search(local, 0).map(|m| (local, m)));
            let Some((where_, m)) = declared else { valid = false; break };
            if re(&format!(r"(?<!&)\&\s*\(*\s*{v}\b")).search(body, 0).is_some() { valid = false; break; }
            let typ = group(where_, &m, 1);
            if types(typ).is_some() {
                let aliases = typedef_aliases(&context, typ);
                if macros.contains(typ) || aliases.len() != 1 || !full(types(typ).unwrap().1, strip(&aliases[0])) { valid = false; break; }
            }
        }
        if !valid { continue; }
        let atext = &source[f_start..f_end];
        let btext = &source[s_start..s_end];
        let both: Text = [atext, btext].concat();
        if super::pattern_repairs::contains(&both, "/*") || super::pattern_repairs::contains(&both, "//") { continue; }
        let swapped: Text = [btext, atext].concat();
        out.push((cs(FAMILY), edit(source, &[(f_start, s_end, swapped)])));
        if out.len() == 4 { break; }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_adjacent_field_stores.variants" => {
            let rows: Vec<Vec<Text>> = items(a[3]).iter().map(|r| items(r).iter().map(|x| text(x)).collect()).collect();
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
