//! shift_back_scale.py: a round-down to a power of two assigned to a local, the scale back written as a left shift
//! (and the reverse, `shift_back_multiply`). `variants` is `None` where Python's `int(x, 0)` would raise on a literal
//! (a leading zero) or the scale does not fit 128 bits: the Python keeps those.
use super::csource::{blank, strip, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span};
use super::wave3_m_util::int0;
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use std::collections::BTreeMap;

type Text = Vec<char>;
const LIMIT: usize = 6;
const NUMBER: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

fn full(p: &str) -> Regex {
    rx(&[&cs(&format!(r"(?:{p})\Z"))], DOTALL)
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn grouped(t: &[char]) -> bool {
    t.first() == Some(&'(') && close(t, 0, '(', ')') == Some(t.len())
}

/// `int(x, 0)`: `None` where Python raises or the value is huge.
fn num(t: &[char]) -> Option<u128> {
    int0(t).ok().flatten()
}

fn u32_cast() -> Regex {
    re(r"\(\s*u32\s*\)")
}

fn unsigned(dividend: &[char], context: &[char]) -> bool {
    let cast = u32_cast();
    if cast.match_at(dividend, 0).is_some() || (grouped(dividend) && cast.match_at(strip(&dividend[1..dividend.len() - 1]), 0).is_some()) {
        return true;
    }
    let read = sub(&re(r"\[[^\[\]]*\]"), dividend, &[]);
    let name_rx = re(&format!(r"(?<!\w)({IDENT})\b(?!\s*(?:\.|->|\())"));
    let names: Vec<Text> = name_rx.find_all(&read).iter().map(|m| group(&read, m, 1).to_vec()).collect();
    !names.is_empty() && names.iter().all(|n| re(&format!(r"\bu32\s+{}\b", st(n))).search(context, 0).is_some())
}

fn bit_length(v: u128) -> u32 {
    128 - v.leading_zeros()
}

/// `_rewrite(value, context)`: `Err(())` for "Python raises", `Ok(None)` for no rewrite.
fn rewrite(value: &[char], context: &[char]) -> Result<Option<Text>, ()> {
    let scaled = full(&format!(r"(.*\S)\s*\*\s*({NUMBER})\s*")).match_at(value, 0);
    let Some(scaled) = scaled else { return Ok(None) };
    let head = group(value, &scaled, 1);
    let scale = num(group(value, &scaled, 2)).ok_or(())?;
    if scale < 2 || scale & (scale - 1) != 0 {
        return Ok(None);
    }
    let shift = bit_length(scale) - 1;
    if grouped(head) {
        let inner = strip(&head[1..head.len() - 1]);
        if let Some(sh) = full(&format!(r".*>>\s*({NUMBER})\s*")).match_at(inner, 0) {
            if num(group(inner, &sh, 1)).ok_or(())? == shift as u128 {
                return Ok(Some(cs(&format!("{} << {shift}", st(head)))));
            }
        }
    }
    let Some(div) = full(&format!(r"(.*\S)\s*/\s*({NUMBER})\s*")).match_at(head, 0) else { return Ok(None) };
    if num(group(head, &div, 2)).ok_or(())? != scale {
        return Ok(None);
    }
    let dividend = group(head, &div, 1);
    let cast = u32_cast();
    let ident = full(IDENT);
    let cast_ok = match cast.match_at(dividend, 0) {
        Some(c) => grouped(strip(&dividend[c[1].unwrap()..])),
        None => false,
    };
    if !(grouped(dividend) || ident.match_at(dividend, 0).is_some()) && !cast_ok {
        return Ok(None);
    }
    if !unsigned(dividend, context) {
        return Ok(None);
    }
    let d = st(dividend);
    Ok(Some(cs(&format!("({d} >> {shift}) << {shift}"))))
}

fn multiplied(value: &[char]) -> Result<Option<Text>, ()> {
    let mut value = value;
    while grouped(value) {
        value = strip(&value[1..value.len() - 1]);
    }
    let Some(back) = full(&format!(r"(.*\S)\s*<<\s*({NUMBER})\s*")).match_at(value, 0) else { return Ok(None) };
    let head = group(value, &back, 1);
    if !grouped(head) {
        return Ok(None);
    }
    let shift = num(group(value, &back, 2)).ok_or(())?;
    let inner = strip(&head[1..head.len() - 1]);
    let shifted = full(&format!(r".*>>\s*({NUMBER})\s*")).match_at(inner, 0);
    if !(0 < shift && shift < 31) {
        return Ok(None);
    }
    let Some(sh) = shifted else { return Ok(None) };
    if num(group(inner, &sh, 1)).ok_or(())? != shift {
        return Ok(None);
    }
    let m = if shift > 3 { format!("{:#x}", 1u64 << shift) } else { (1u64 << shift).to_string() };
    Ok(Some(cs(&format!("{} * {m}", st(head)))))
}

fn expanded(value: &[char], macros: &BTreeMap<Text, (Text, Text)>) -> Text {
    let Some(call) = full(&format!(r"({IDENT})\s*(\(.*\))\s*")).match_at(value, 0) else { return value.to_vec() };
    let (name, argument) = (group(value, &call, 1), group(value, &call, 2));
    let Some((parameter, body)) = macros.get(name) else { return value.to_vec() };
    if !grouped(argument) {
        return value.to_vec();
    }
    let mut argument = strip(&argument[1..argument.len() - 1]).to_vec();
    if full(IDENT).match_at(&argument, 0).is_none() {
        argument = cs(&format!("({})", st(&argument)));
    }
    let p = st(parameter);
    let wrapped = if argument.first() == Some(&'(') { argument.clone() } else { cs(&format!("({})", st(&argument))) };
    let body = sub(&re(&format!(r"\(\s*{p}\s*\)")), body, &wrapped);
    let body = sub(&re(&format!(r"(?<![\w.>]){p}\b")), &body, &argument);
    let double = cs(&format!("(({}))", st(&argument)));
    let single = cs(&format!("({})", st(&argument)));
    // `str.replace`
    let mut out = vec![];
    let mut i = 0;
    while i < body.len() {
        if body[i..].starts_with(&double) {
            out.extend(&single);
            i += double.len();
        } else {
            out.push(body[i]);
            i += 1;
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&clean);
    let mut both = header.to_vec();
    both.push('\n');
    both.extend_from_slice(source);
    let macro_rx = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\(({IDENT})\)[ \t]+([^\n\\]+)$"));
    let mut macros: BTreeMap<Text, (Text, Text)> = BTreeMap::new();
    for m in macro_rx.find_all(&both) {
        macros.insert(group(&both, &m, 1).to_vec(), (group(&both, &m, 2).to_vec(), strip(group(&both, &m, 3)).to_vec()));
    }
    let assign = re(&format!(r"(?<![\w.>\]])({IDENT})\s*=(?!=)\s*([^;={{}}]+);"));
    let tail_rx = re(r"(?:\A|[;{}:)])\s*\Z");
    let (mut sites, mut back): (Vec<(usize, usize, Text)>, Vec<(usize, usize, Text)>) = (vec![], vec![]);
    for hit in finditer(&assign, &clean, part.opening, part.end) {
        let (hs, _) = span(&hit, 0);
        if tail_rx.search(&clean[..hs], 0).is_none() {
            continue;
        }
        let (vs, ve) = span(&hit, 2);
        let rs = {
            let mut e = ve;
            while e > vs && crate::scan::py_isspace(clean[e - 1]) {
                e -= 1;
            }
            e
        };
        let (start, end) = (vs, rs);
        let value = &source[start..end];
        if value != &clean[start..end] || value.iter().filter(|&&c| c == '(').count() != value.iter().filter(|&&c| c == ')').count() {
            continue;
        }
        if let Some(new) = rewrite(value, &context).ok()? {
            sites.push((start, end, new));
        }
        if let Some(new) = multiplied(&expanded(value, &macros)).ok()? {
            back.push((start, end, new));
        }
    }
    let mut out = vec![];
    for (family, found) in [("shift_back_scale", &sites), ("shift_back_multiply", &back)] {
        let mut children: Vec<(Text, Text)> = found.iter().map(|s| (cs(family), edit(source, std::slice::from_ref(s)))).collect();
        if found.len() > 1 {
            children.insert(0, (cs(family), edit(source, found)));
        }
        children.truncate(LIMIT);
        out.extend(children);
    }
    let _ = escape;
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shift_back_scale.variants" => {
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
