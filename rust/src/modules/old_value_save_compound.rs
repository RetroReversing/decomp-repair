//! old_value_save_compound.py: a field's old value saved elsewhere through temporaries and the field then advanced,
//! written `G = F; F += K;`. `variants(source, name)` answers `Err(())` (`ni`) where the Python raises (`str.index`
//! on text without the side it names).
use super::csource::{rfind_char, strip};
use super::increment_old_value_copy::{assignment, strip_wrap, WIDE};
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, View, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{group, re, slice, slice_from, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::pyre::DOTALL;
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "old_value_save_compound";
const LIMIT: usize = 8;
const AHEAD: usize = 6;

fn step_pattern() -> String {
    format!(r"(?:{NUMBER}|{IDENT})")
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn flat(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}
fn find_sub(t: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(from);
    }
    (from..t.len().saturating_sub(needle.len() - 1)).find(|&i| t[i..].starts_with(needle))
}

/// `_memory(text, part)`: an lvalue in memory that can be read again.
fn memory(text: &[char], part: &View) -> bool {
    if text.is_empty() || re(r"\+\+|--(?!>)|=|\?|\bvolatile\b").search(text, 0).is_some() {
        return false;
    }
    for call in re(&format!(r"\b({IDENT})\s*\(")).find_all(text) {
        let n = st(group(text, &call, 1));
        if n != "M2C_FIELD" && n != "sizeof" {
            return false;
        }
    }
    let cast = re(r"^M2C_FIELD\s*\([^,]*(?:\([^()]*\)[^,]*)*,\s*(?P<type>[^,]*?)\s*\*\s*,");
    let deref = re(r"^\*\s*\(\s*(?P<type>[A-Za-z_][\w\s]*?)\s*\*\s*\)");
    let found = cast.match_at(text, 0).map(|m| (m, &cast)).or_else(|| deref.match_at(text, 0).map(|m| (m, &deref)));
    if let Some((m, r)) = found {
        let g = r.names["type"];
        let kind = &text[m[2 * g].unwrap()..m[2 * g + 1].unwrap()];
        if full(&format!(r"{INTEGER}|signed|unsigned(?:\s+long)?|long"), kind).is_none() {
            return false;
        }
    }
    if full(IDENT, text).is_some() {
        let whole = slice(&part.clean, 0, part.end);
        let from = (rfind_char(whole, '}', part.opening) + 1) as usize;
        return re(&format!(r"\b(?!return\b){IDENT}[\s*]+{}\s*(?=[;,)\[=])", st(text))).search(slice_from(whole, from), 0).is_none();
    }
    re(r"M2C_FIELD\s*\(|\*").match_at(text, 0).is_some() || re(r"->|\[|\.").search(text, 0).is_some()
}

type Values = Vec<(Text, &'static str)>;

fn lookup(values: &Values, key: &[char]) -> Option<&'static str> {
    values.iter().find(|(k, _)| k.as_slice() == key).map(|(_, v)| *v)
}

/// `_operand(text, values)`: (local, operator, step).
fn operand(text: &[char], values: &Values) -> Option<(Text, Option<Text>, Option<Text>)> {
    let text = strip_wrap(text);
    if lookup(values, &text).is_some() {
        return Some((text, None, None));
    }
    let step = step_pattern();
    if let Some(h) = full(&format!(r"({IDENT})\s*([+-])\s*({step})"), &text) {
        let var = group(&text, &h, 1);
        if lookup(values, var).is_some() {
            return Some((var.to_vec(), Some(group(&text, &h, 2).to_vec()), Some(group(&text, &h, 3).to_vec())));
        }
    }
    if let Some(h) = full(&format!(r"({step})\s*\+\s*({IDENT})"), &text) {
        let var = group(&text, &h, 2);
        if lookup(values, var).is_some() {
            return Some((var.to_vec(), Some(cs("+")), Some(group(&text, &h, 1).to_vec())));
        }
    }
    None
}

/// `(begin, stop, G, F, operator, step, locals)`.
type Run = (usize, usize, Text, Text, Text, Text, Vec<Text>);

fn spelled(source: &[char], clean: &[char], low: usize, high: usize, side: &[char]) -> R<Text> {
    let text = slice(clean, low, high);
    let trimmed_len = {
        let mut e = text.len();
        while e > 0 && py_isspace(text[e - 1]) {
            e -= 1;
        }
        e
    };
    let from = if text[..trimmed_len].ends_with(side) {
        text.iter().position(|&c| c == '=').ok_or(())? + 1
    } else {
        0
    };
    let at = find_sub(text, side, from).ok_or(())?;
    Ok(slice(source, low + at, low + at + side.len()).to_vec())
}

fn run(source: &[char], part: &View, segments: &[(usize, usize, char)], index: usize, scalars: &BTreeMap<Text, Decl>) -> R<Option<Run>> {
    let clean = &part.clean;
    let (begin, stop, mark) = segments[index];
    let first = if mark == ';' { assignment(strip(slice(clean, begin, stop))) } else { None };
    let Some(first) = first else { return Ok(None) };
    if !scalars.contains_key(&first.0) {
        return Ok(None);
    }
    let load = strip_wrap(&first.1);
    if !memory(&load, part) {
        return Ok(None);
    }
    let compound = super::rx(&[&cs(r"(?:(?P<left>.+?)\s*(?P<op>[+-])=(?!=)\s*(?P<right>.+))\Z")], DOTALL);
    let step_text = step_pattern();
    let mut values: Values = vec![(first.0.clone(), "old")];
    let mut step: Option<(Text, Text)> = None;
    let mut saved: Option<Text> = None;
    let hi = (index + 1 + AHEAD).min(segments.len());
    for &(start, end, mark) in &segments[index + 1..hi] {
        if mark != ';' {
            return Ok(None);
        }
        let text = strip(slice(clean, start, end));
        if let Some(c) = compound.match_at(text, 0) {
            let g = |n: &str| {
                let i = compound.names[n];
                &text[c[2 * i].unwrap()..c[2 * i + 1].unwrap()]
            };
            let (left, right) = (strip(g("left")), strip(g("right")));
            if full(&step_text, right).is_none() || step.is_some() {
                return Ok(None);
            }
            if lookup(&values, left).is_some() {
                step = Some((g("op").to_vec(), right.to_vec()));
                for v in values.iter_mut() {
                    if v.0.as_slice() == left {
                        v.1 = "new";
                    }
                }
                continue;
            }
            if flat(left) == flat(&load) && saved.is_some() {
                let field = spelled(source, clean, start, end, left)?;
                return Ok(Some((begin, end, saved.unwrap(), field, g("op").to_vec(), right.to_vec(), values.into_iter().map(|v| v.0).collect())));
            }
            return Ok(None);
        }
        let Some((left, right)) = assignment(text) else { return Ok(None) };
        let Some((var, operator, constant)) = operand(&right, &values) else { return Ok(None) };
        let var_state = lookup(&values, &var).unwrap();
        if operator.is_some() && (step.is_some() || var_state != "old") {
            return Ok(None);
        }
        let kind: &'static str = if operator.is_some() { "new" } else { var_state };
        if let Some(op) = &operator {
            step = Some((op.clone(), constant.clone().unwrap()));
        }
        if scalars.contains_key(&left) {
            match values.iter_mut().find(|v| v.0 == left) {
                Some(v) => v.1 = kind,
                None => values.push((left.clone(), kind)),
            }
        } else if flat(&left) == flat(&load) {
            if kind != "new" || saved.is_none() {
                return Ok(None);
            }
            let field = spelled(source, clean, start, end, &left)?;
            let (op, amount) = step.clone().ok_or(())?;
            return Ok(Some((begin, end, saved.unwrap(), field, op, amount, values.into_iter().map(|v| v.0).collect())));
        } else if kind == "old" && saved.is_none() && operator.is_none() && memory(&left, part) {
            saved = Some(spelled(source, clean, start, end, &left)?);
        } else {
            return Ok(None);
        }
    }
    Ok(None)
}

fn site(source: &[char], part: &View, segments: &[(usize, usize, char)], index: usize, scalars: &BTreeMap<Text, Decl>) -> R<Option<Vec<Edit>>> {
    let Some((begin, stop, saved, field, operator, step, used)) = run(source, part, segments, index, scalars)? else { return Ok(None) };
    for var in &used {
        let uses = refs(part, &scalars[var]);
        if uses.iter().any(|&(s, _)| !(begin <= s && s < stop)) {
            return Ok(None);
        }
        let v = st(&escape(var));
        let word = re(&format!(r"(?<![\w.>])(?<!->){v}\b"));
        if word.search(&saved, 0).is_some() || word.search(&field, 0).is_some() || &step == var {
            return Ok(None);
        }
    }
    let name = flat(&saved);
    if name == flat(&field) || step == name {
        return Ok(None);
    }
    if full(IDENT, &name).is_some() && re(&format!(r"(?<![\w.>]){}\b", st(&name))).search(&field, 0).is_some() {
        return Ok(None);
    }
    let clean = &part.clean;
    let line = (rfind_char(clean, '\n', begin) + 1) as usize;
    let lead = slice(clean, line, begin);
    let indent: Text = if strip(lead).is_empty() { lead.to_vec() } else { vec![] };
    let mut text = saved.clone();
    text.extend(cs(" = "));
    text.extend_from_slice(&field);
    text.extend(cs(";\n"));
    text.extend_from_slice(&indent);
    text.extend_from_slice(&field);
    text.push(' ');
    text.extend_from_slice(&operator);
    text.extend(cs("= "));
    text.extend_from_slice(&step);
    text.push(';');
    let mut changes: Vec<Edit> = vec![(begin, stop + 1, text)];
    for var in &used {
        let decl = &scalars[var];
        let line = (rfind_char(clean, '\n', decl.start) + 1) as usize;
        let after = decl.end;
        if strip(slice(clean, line, decl.start)).is_empty() && clean.get(after) == Some(&'\n') {
            changes.push((line, after + 1, vec![]));
        }
    }
    Ok(Some(changes))
}

/// `_segments(clean, start, end)` as the Python loop spells it.
fn segments_of(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize, char)> {
    let (mut found, mut depth, mut begin) = (vec![], 0i64, start);
    for at in start..end.min(clean.len()) {
        let c = clean[at];
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if depth == 0 && (c == ';' || c == '{' || c == '}') {
            let piece = slice(clean, begin, at);
            let lead = piece.iter().take_while(|&&x| py_isspace(x)).count();
            found.push((begin + lead, at, c));
            begin = at + 1;
        }
    }
    found
}

pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:asm|__asm__|goto)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let mut scalars: BTreeMap<Text, Decl> = BTreeMap::new();
    for decl in locals_for(&part) {
        if full(WIDE, decl.type_(&part)).is_some() {
            scalars.insert(decl.name(&part).to_vec(), decl);
        }
    }
    if scalars.is_empty() {
        return Ok(vec![]);
    }
    let segments = segments_of(&part.clean, part.opening + 1, part.end - 1);
    let mut sites: Vec<Vec<Edit>> = vec![];
    for index in 0..segments.len() {
        if let Some(changes) = site(source, &part, &segments, index, &scalars)? {
            if !changes.is_empty() && !sites.iter().any(|other| changes[0].0 < other[0].1) {
                sites.push(changes);
            }
        }
    }
    let mut chosen: Vec<Vec<&Vec<Edit>>> = vec![];
    if sites.len() > 1 {
        chosen.push(sites.iter().collect());
    }
    chosen.extend(sites.iter().map(|s| vec![s]));
    let mut results: Vec<(String, Text)> = vec![];
    for group in chosen.into_iter().take(LIMIT) {
        let unique: BTreeSet<Edit> = group.iter().flat_map(|s| s.iter().cloned()).collect();
        let edits: Vec<Edit> = unique.into_iter().collect();
        let text = edit(source, &edits);
        let item = (FAMILY.to_string(), text.clone());
        if text != source && !results.contains(&item) {
            results.push(item);
        }
    }
    Ok(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "old_value_save_compound.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
