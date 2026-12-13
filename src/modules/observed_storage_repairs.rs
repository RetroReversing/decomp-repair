//! observed_storage_repairs.py: small storage repairs enabled by measured reloads and stack displacements. Complete;
//! `None` (`ni`) only where Python's `int()` of a count literal raises or the value does not fit an `i128`.
use super::call_lifetime_repairs::block_path;
use super::compiler_phase_repairs::fresh;
use super::csource::blank;
use super::integer_repair_support::{edit, integer, plain_repair_view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice, span};
use super::wave3_m_util::strip;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const RELOAD: &str = "staged_field_reload";
const STACK: &str = "adjacent_stack_redistribution";
const FLOAT: &str = r"(?:f32|float|f64|double)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn array_pattern() -> String {
    format!(r"({FLOAT}|u8|s8|u16|s16|u32|s32|char|short|int)\s+({IDENT})\s*\[\s*({NUMBER})\s*\]\s*;")
}

fn width_of(kind: &str) -> Option<usize> {
    Some(match kind {
        "float" | "f32" | "s32" | "u32" | "int" => 4,
        "double" | "f64" => 8,
        "u8" | "s8" | "char" => 1,
        "u16" | "s16" | "short" => 2,
        _ => return None,
    })
}

fn collapse(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `_float_field(context, base, field)`: the float type of `field` in the record `base` points to, `None` unless exactly one.
fn float_field(context: &[char], base: &[char], field: &[char]) -> Option<Text> {
    let pointer = re(&format!(r"\b((?:struct\s+)?{IDENT})\s*\*\s*{}\s*(?=[,);=])", esc(base)));
    let mut types: Vec<Text> = vec![];
    for m in pointer.find_all(context) {
        let t = group(context, &m, 1).to_vec();
        if !types.contains(&t) {
            types.push(t);
        }
    }
    if types.len() != 1 {
        return None;
    }
    let wanted = collapse(&types[0]);
    let mut fields: Vec<Text> = vec![];
    let record_re = re(&format!(r"\b(typedef\s+)?struct(?:\s+({IDENT}))?\s*\{{"));
    let alias_re = re(&format!(r"\s*({IDENT})\s*;"));
    let member_re = re(&format!(r"(?:^|;)\s*({FLOAT})\s+{}\s*;", esc(field)));
    for record in record_re.find_all(context) {
        let Some(end) = close(context, record[1].unwrap() - 1, '{', '}') else { continue };
        let alias = if record[2].is_some() { alias_re.match_at(&context[end..], 0).map(|m| group(&context[end..], &m, 1).to_vec()) } else { None };
        let record_name = if record[4].is_some() { group(context, &record, 2).to_vec() } else { cs("None") };
        let mut full = cs("struct ");
        full.extend(record_name);
        if wanted == full || alias.as_ref().is_some_and(|a| *a == wanted) {
            let inner = slice(context, record[1].unwrap(), end.saturating_sub(1));
            if let Some(member) = member_re.search(inner, 0) {
                fields.push(group(inner, &member, 1).to_vec());
            }
        }
    }
    if fields.len() == 1 { Some(fields.remove(0)) } else { None }
}

/// `staged_reload(source, name, header, width)`.
pub fn staged_reload(source: &[char], name: &[char], header: &[char], width: isize) -> Vec<(String, Text)> {
    let Some(part) = plain_repair_view(source, name, header) else { return vec![] };
    if (width != 4 && width != 8) || re(r"\b(?:asm|__asm__|goto|volatile)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    let stores = re(&format!(r"({IDENT}\s*->\s*{IDENT})\s*=(?!=)\s*[^;{{}}]+;"));
    let mut options: Vec<Text> = vec![];
    for write in finditer(&stores, &part.clean, part.opening + 1, part.end.saturating_sub(1)) {
        let field_text = group(&part.clean, &write, 1);
        let arrow = field_text.windows(2).position(|w| w == ['-', '>']).unwrap();
        let base = strip(&field_text[..arrow]).to_vec();
        let field = strip(&field_text[arrow + 2..]).to_vec();
        let prefix = rstrip(slice(&part.clean, part.opening + 1, write[0].unwrap()));
        if let Some(&l) = prefix.last() {
            if !";{}".contains(l) {
                continue;
            }
        }
        let kind = float_field(&context, &base, &field);
        if kind.as_ref().and_then(|k| width_of(&st(k))) != Some(width as usize) {
            continue;
        }
        let kind = kind.unwrap();
        let (b, f) = (esc(&base), esc(&field));
        let between = re(&format!(r"\s*{b}\s*->\s*(?!{f}\b){IDENT}\s*=(?!=)\s*(?:{NUMBER}|{IDENT})\s*;"));
        let wend = write[1].unwrap();
        let mut end = wend;
        loop {
            match between.match_at(&part.clean, end) {
                Some(store) if end - wend < 300 => end = store[1].unwrap(),
                _ => break,
            }
        }
        if end == wend {
            continue;
        }
        let copy_re = re(&format!(r"\s*{b}\s*->\s*(?!{f}\b){IDENT}\s*=\s*({b}\s*->\s*{f})\s*;"));
        let tail = &part.clean[end..];
        let Some(copy) = copy_re.match_at(tail, 0) else { continue };
        let lhs = slice(source, write[2].unwrap(), write[3].unwrap()).to_vec();
        let temp = fresh(source, header, "repair_reload");
        let stop = end + copy[1].unwrap();
        let k = st(&kind);
        let mut open_text = cs(&format!("{{ {k} {temp}; "));
        let mut tail_text = cs(&format!(" {temp} = *(volatile {k} *)&("));
        tail_text.extend(lhs);
        tail_text.extend(cs(");"));
        open_text.shrink_to_fit();
        options.push(edit(
            source,
            &[
                (write[0].unwrap(), write[0].unwrap(), open_text),
                (wend, wend, tail_text),
                (end + copy[2].unwrap(), end + copy[3].unwrap(), cs(&temp)),
                (stop, stop, cs(" }")),
            ],
        ));
        if options.len() > 1 {
            return vec![];
        }
    }
    options.into_iter().map(|c| (RELOAD.to_string(), c)).collect()
}

/// `redistribute(source, name, header, displacements)`. `None`: Python's `int()` of a count raises (keep the Python).
pub fn redistribute(source: &[char], name: &[char], header: &[char], displacements: &[i64]) -> Option<Vec<(String, Text)>> {
    let Some(part) = plain_repair_view(source, name, header) else { return Some(vec![]) };
    if displacements.is_empty() || re(r"\b(?:asm|__asm__|goto)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let array = re(&array_pattern());
    let arrays: Vec<Vec<Option<usize>>> = finditer(&array, clean, part.opening + 1, part.end.saturating_sub(1))
        .into_iter()
        .filter(|a| {
            block_path(&part, a[0].unwrap()) == vec![part.opening]
                && matches!(rstrip(slice(clean, part.opening + 1, a[0].unwrap())).last(), None | Some(';'))
        })
        .collect();
    let mut result: Vec<(String, Text)> = vec![];
    for k in 0..arrays.len().saturating_sub(1) {
        let (first, second) = (&arrays[k], &arrays[k + 1]);
        if !strip(slice(clean, first[1].unwrap(), second[0].unwrap())).is_empty() || group(clean, first, 1) != group(clean, second, 1) {
            continue;
        }
        let tail = slice(clean, second[1].unwrap(), part.end);
        for (spare, used) in [(first, second), (second, first)] {
            let used_name = esc(group(clean, used, 2));
            let spare_name = esc(group(clean, spare, 2));
            if re(&format!(r"\b{spare_name}\b")).search(tail, 0).is_some() || re(&format!(r"\b{used_name}\b")).search(tail, 0).is_none() {
                continue;
            }
            if re(&format!(r"\bsizeof(?:\s*\()*\s*{used_name}\b|(?&)\s*{used_name}\b(?!\s*\[)")).search(tail, 0).is_some() {
                continue;
            }
            let width = width_of(&st(group(clean, used, 1))).unwrap() as i64;
            let set: BTreeSet<i64> = displacements.iter().filter(|&&d| d != 0 && d % width == 0).map(|d| d.abs() / width).collect();
            let mut amounts: Vec<i64> = set.into_iter().collect();
            if width == 4 && amounts.contains(&2) && !amounts.contains(&1) {
                amounts.push(1);
            }
            for &amount in amounts.iter().take(2) {
                let spare_count = integer(group(clean, spare, 3))?;
                if !(0 < amount as i128 && (amount as i128) < spare_count) {
                    continue;
                }
                let used_count = integer(group(clean, used, 3))?;
                let (s_span, u_span) = (span(spare, 3), span(used, 3));
                result.push((
                    STACK.to_string(),
                    edit(
                        source,
                        &[
                            (s_span.0, s_span.1, cs(&(spare_count - amount as i128).to_string())),
                            (u_span.0, u_span.1, cs(&(used_count + amount as i128).to_string())),
                        ],
                    ),
                ));
                if result.len() == 4 {
                    return Some(result);
                }
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let out = |r: Vec<(String, Text)>| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "observed_storage_repairs.staged_reload" => Some(out(staged_reload(&text(a[0]), &text(a[1]), &text(a[2]), int(a[3])))),
        "observed_storage_repairs.redistribute" => {
            let d: Vec<i64> = items(a[3]).iter().map(|x| x.parse().unwrap()).collect();
            Some(redistribute(&text(a[0]), &text(a[1]), &text(a[2]), &d).map_or("ni".to_string(), out))
        }
        _ => None,
    }
}
