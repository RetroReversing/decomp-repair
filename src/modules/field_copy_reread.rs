//! field_copy_reread.py: locals that only hold a copy of a field, written as the field wherever they are read.
//! Public: [`variants`]`(source, name)`. `Err(())` (answered `ni`) only where the Python raises (`int(offset, 0)` rejects a
//! decimal offset with a leading zero, or one beyond 128 bits) or where the control-flow port is beyond its nesting limit
//! (`local_flow::TooDeep`).
use super::csource::sub;
use super::integer_repair_support::{edit, IDENT};
use super::local_flow::{analyze_checked, Flow};
use super::pattern_repairs::{close, finditer, re, Edit};
use super::scaffold_strip::unfence;
use super::wave3_m_util::{fullmatch, int0, strip};
use super::cs;
use crate::pyre::DOTALL;
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: super::RustRepairMeta = super::RustRepairMeta {
    module: "field_copy_reread",
    families: &["field_copy_reread", "field_copy_reread_arity"],
    needs: &["source", "name", "asm"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "field_copy_reread";
const ARITY_FAMILY: &str = "field_copy_reread_arity";
const MAX_VARIABLES: usize = 12;
const NUMBER: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const NOT_CALLS: [&str; 8] = ["if", "while", "for", "switch", "return", "sizeof", "M2C_FIELD", "M2C_BITWISE"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn sizes(t: &str) -> Option<i128> {
    Some(match t {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "int" | "long" => 4,
        _ => return None,
    })
}
fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}
fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn gr<'a>(t: &'a [char], m: &Caps, k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}
fn assign(t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(r"\s*(?P<lhs>[^;=]+?)\s*(?P<op>(?:<<|>>|[-+*/%&|^])?=)(?!=)\s*(?P<rhs>.*?)\s*;?\s*")], DOTALL, t)
}
fn cast_field(t: &[char]) -> Option<Caps> {
    full(&format!(r"\*\s*\(\s*({IDENT})\s*\*\s*\)\s*\(\s*\(\s*(?:u8|s8|char)\s*\*\s*\)\s*({IDENT})\s*\+\s*({NUMBER})\s*\)"), t)
}
fn macro_field(t: &[char]) -> Option<Caps> {
    full(&format!(r"M2C_FIELD\s*\(\s*({IDENT})\s*,\s*({IDENT})\s*\*\s*,\s*({NUMBER})\s*\)"), t)
}

/// `_unwrap(text)`.
fn unwrap(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && close(&t, 0, '(', ')') == Some(t.len()) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

#[derive(Clone, PartialEq, Debug)]
enum Key {
    Off(u128),
    Member(Text),
}
#[derive(Clone, Debug)]
pub(crate) struct Field {
    base: Text,
    key: Key,
    size: Option<i128>,
}

/// `_field(text)`: `(base, offset or member, size or None)` when the whole expression is one field; `Ok(None)`: not a field.
pub(crate) fn field(text: &[char]) -> R<Option<Field>> {
    let t = unwrap(text);
    let (hit, base_i, type_i) = match cast_field(&t) {
        Some(h) => (Some(h), 2, 1),
        None => match macro_field(&t) {
            Some(h) => (Some(h), 1, 2),
            None => (None, 0, 0),
        },
    };
    if let Some(h) = hit {
        let size = sizes(&st(gr(&t, &h, type_i)));
        // `int(offset, 0)` runs only when the size is known
        return Ok(match size {
            Some(s) => Some(Field { base: gr(&t, &h, base_i).to_vec(), key: Key::Off(int0(gr(&t, &h, 3))?.ok_or(())?), size: Some(s) }),
            None => None,
        });
    }
    Ok(full(&format!(r"({IDENT})\s*->\s*({IDENT})"), &t).map(|h| Field { base: gr(&t, &h, 1).to_vec(), key: Key::Member(gr(&t, &h, 2).to_vec()), size: None }))
}

pub(crate) fn may_touch(stored: &Field, f: &Field) -> bool {
    if stored.base != f.base {
        return true;
    }
    match (&stored.key, &f.key) {
        (Key::Off(a), Key::Off(b)) => {
            let (a, b) = (*a as i128, *b as i128);
            a < b + f.size.unwrap() && b < a + stored.size.unwrap()
        }
        (Key::Member(a), Key::Member(b)) => a == b,
        _ => true,
    }
}

fn calls(text: &[char]) -> bool {
    has(&format!(r"\(\s*\*\s*{IDENT}\s*\)\s*\("), text)
        || re(&format!(r"\b({IDENT})\s*\(")).find_all(text).iter().any(|h| !NOT_CALLS.contains(&st(gr(text, h, 1)).as_str()))
}

fn kills(text: &[char], f: &Field, names: &BTreeSet<Text>) -> R<bool> {
    if calls(text) {
        return Ok(true);
    }
    if let Some(h) = assign(text) {
        let left = strip(gr(text, &h, 1));
        let rest = gr(text, &h, 3);
        if has(r"(?<![=!<>])=(?!=)|\+\+|--", rest) {
            return Ok(true);
        }
        if left == &f.base[..] {
            return Ok(true);
        }
        if names.contains(left) || full(&format!(r"(?:{IDENT}\s+)+\**\s*{IDENT}"), left).is_some() {
            return Ok(false);
        }
        return Ok(match field(left)? {
            None => true,
            Some(s) => may_touch(&s, f),
        });
    }
    Ok(has(r"(?<![=!<>])=(?!=)|<<=|>>=|\+\+|--", text))
}

fn holds(declared: &[char], f: &Field, expression: &[char]) -> bool {
    let d: Text = declared.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ');
    let u = unwrap(expression);
    let cast = cast_field(&u).map(|h| (h, 1)).or_else(|| macro_field(&u).map(|h| (h, 2)));
    let Some((h, ti)) = cast else { return true };
    let kind = gr(&u, &h, ti);
    d == kind || (sizes(&st(&d)).unwrap_or(0) == 4 && f.size.unwrap() < 4)
}

type Preds = BTreeMap<usize, Vec<usize>>;

fn stored_mask(flow: &Flow, source: &[char], preds: &Preds, index: usize, rhs: &[char]) -> R<Option<(Field, Text)>> {
    let u = unwrap(rhs);
    let Some(hit) = full(&format!(r"({IDENT})\s*&\s*(0[xX][fF]{{2}}(?:[fF]{{2}})?|255|65535)[uU]?"), &u) else { return Ok(None) };
    let value = gr(&u, &hit, 1).to_vec();
    let width = if int0(gr(&u, &hit, 2))? == Some(0xFF) { 1 } else { 2 };
    let clean = &flow.part.clean;
    let empty: Vec<usize> = vec![];
    let mut before: &Vec<usize> = preds.get(&index).unwrap_or(&empty);
    while before.len() == 1 && strip(&clean[flow.nodes[before[0]].start..flow.nodes[before[0]].end]) == ['0'] {
        before = preds.get(&before[0]).unwrap_or(&empty);
    }
    if before.len() != 1 {
        return Ok(None);
    }
    let node = &flow.nodes[before[0]];
    let ntext = &clean[node.start..node.end];
    let store = assign(ntext);
    let mut names: Vec<Text> = vec![value.clone()];
    if let Some(s) = &store {
        if gr(ntext, s, 2) == ['='] && !names.contains(&unwrap(gr(ntext, s, 3))) {
            let earlier = preds.get(&before[0]).unwrap_or(&empty);
            if earlier.len() == 1 {
                let other = &flow.nodes[earlier[0]];
                let otext = &clean[other.start..other.end];
                if let Some(c) = assign(otext) {
                    if gr(otext, &c, 2) == ['='] && unwrap(gr(otext, &c, 3)) == value {
                        let last = gr(otext, &c, 1).split(|&ch| crate::scan::py_isspace(ch)).filter(|w| !w.is_empty()).last().ok_or(())?;
                        names.push(last.to_vec());
                    }
                }
            }
        }
    }
    let Some(s) = store else { return Ok(None) };
    if gr(ntext, &s, 2) != ['='] || !names.contains(&unwrap(gr(ntext, &s, 3))) {
        return Ok(None);
    }
    let lhs = gr(ntext, &s, 1);
    let Some(f) = field(lhs)? else { return Ok(None) };
    let ul = unwrap(lhs);
    if f.size != Some(width) || (cast_field(&ul).is_none() && macro_field(&ul).is_none()) {
        return Ok(None);
    }
    let (a, b) = (node.start + s[2].unwrap(), node.start + s[3].unwrap());
    let text = source[a..b].to_vec();
    Ok(if has(r"\(\s*u(?:8|16)\s*\*", &text) { Some((f, text)) } else { None })
}

fn plan(flow: &Flow, source: &[char], vtype: &[char], name: &[char]) -> R<Vec<Edit>> {
    let clean = &flow.part.clean;
    let n = st(name);
    if has(&format!(r"(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--|(?:<<|>>|[-+*/%&|^])=)"), clean) {
        return Ok(vec![]);
    }
    let mut preds: Preds = BTreeMap::new();
    for (index, node) in flow.nodes.iter().enumerate() {
        for &child in &node.successors {
            preds.entry(child).or_default().push(index);
        }
    }
    let mut definitions: Vec<(usize, Option<(Field, Text)>)> = vec![];
    for (index, node) in flow.nodes.iter().enumerate() {
        if !node.defines.contains(name) {
            continue;
        }
        let ntext = &clean[node.start..node.end];
        let Some(hit) = assign(ntext) else { continue };
        if strip(gr(ntext, &hit, 1)) != name || gr(ntext, &hit, 2) != ['='] {
            continue;
        }
        let (start, end) = (node.start + hit[6].unwrap(), node.start + hit[7].unwrap());
        let expr = &clean[start..end];
        let f = field(expr)?;
        let value = match f {
            Some(f) if holds(vtype, &f, expr) => Some((f.clone(), strip(&source[start..end]).to_vec())),
            _ => stored_mask(flow, source, &preds, index, expr)?,
        };
        definitions.push((index, value));
    }
    let mut reads: BTreeMap<usize, BTreeSet<Option<Text>>> = BTreeMap::new();
    let mut uses_of: Vec<(usize, BTreeSet<usize>)> = vec![];
    let unsafe_re = re(&format!(r"\(\s*[^()]*\b{n}\b"));
    for (index, value) in &definitions {
        let mut used: BTreeSet<usize> = BTreeSet::new();
        let mut pending: Vec<(usize, bool)> = flow.nodes[*index].successors.iter().map(|&c| (c, false)).collect();
        let mut seen: BTreeSet<(usize, bool)> = BTreeSet::new();
        while let Some((at, mut dirty)) = pending.pop() {
            if !seen.insert((at, dirty)) {
                continue;
            }
            let node = &flow.nodes[at];
            let text = &clean[node.start..node.end];
            if node.uses.contains(name) {
                used.insert(at);
                let mut uns = value.is_none() || dirty;
                if !uns && calls(text) && unsafe_re.search(text, 0).is_none() {
                    uns = true;
                }
                reads.entry(at).or_default().insert(if uns { None } else { Some(value.as_ref().unwrap().1.clone()) });
            }
            if node.defines.contains(name) {
                continue;
            }
            if let (Some(v), false) = (value, dirty) {
                dirty = kills(text, &v.0, &flow.names)?;
            }
            pending.extend(node.successors.iter().map(|&c| (c, dirty)));
        }
        uses_of.push((*index, used));
    }
    let good: BTreeMap<usize, Text> = reads
        .iter()
        .filter(|(_, t)| t.len() == 1 && !t.contains(&None))
        .map(|(at, t)| (*at, t.iter().next().unwrap().clone().unwrap()))
        .collect();
    let mut edits: Vec<Edit> = vec![];
    let use_re = re(&format!(r"(?<![\w.>])(?<!->){n}\b"));
    for (at, text) in &good {
        let node = &flow.nodes[*at];
        let part = &clean[node.start..node.end];
        let skip = match assign(part) {
            Some(h) if strip(gr(part, &h, 1)) == name => h[3].unwrap(),
            _ => 0,
        };
        let mut replacement = cs("(");
        replacement.extend(unwrap(text));
        replacement.push(')');
        for u in use_re.find_all(part) {
            if u[0].unwrap() >= skip {
                edits.push((node.start + u[0].unwrap(), node.start + u[1].unwrap(), replacement.clone()));
            }
        }
    }
    for (index, used) in &uses_of {
        let def = &definitions.iter().find(|(i, _)| i == index).unwrap().1;
        if def.is_some() && !used.is_empty() && used.iter().all(|u| good.contains_key(u)) {
            let node = &flow.nodes[*index];
            edits.push((node.start, node.end, vec![]));
        }
    }
    Ok(edits)
}

fn tidy(text: &[char]) -> Text {
    sub(&re(r"\bdo\s*\{\s*\}\s*while\s*\(\s*0\s*\)\s*;"), text, &[])
}

fn apply(source: &[char], edits: Vec<Edit>) -> Option<Text> {
    let ordered: BTreeSet<Edit> = edits.into_iter().collect();
    let mut taken: i64 = -1;
    let mut kept: Vec<Edit> = vec![];
    for (start, end, new) in ordered {
        if (start as i64) < taken {
            return None;
        }
        taken = end as i64;
        kept.push((start, end, new));
    }
    Some(tidy(&edit(source, &kept)))
}

fn flow_of(source: &[char], name: &[char]) -> R<Option<Flow>> {
    analyze_checked(source, name, None, false).map_err(|_| ())
}

/// `_rewrite(source, name, only=None)`: `(text or None, changed locals)`.
fn rewrite(source: &[char], name: &[char], only: Option<&[char]>) -> R<(Option<Text>, Vec<Text>)> {
    let Some(flow) = flow_of(source, name)? else { return Ok((None, vec![])) };
    let (mut edits, mut changed): (Vec<Edit>, Vec<Text>) = (vec![], vec![]);
    for decl in &flow.locals {
        let vname = decl.name(&flow.part);
        if only.is_some_and(|o| o != vname) {
            continue;
        }
        let found = plan(&flow, source, decl.type_(&flow.part), vname)?;
        if !found.is_empty() {
            edits.extend(found);
            changed.push(vname.to_vec());
        }
        if changed.len() >= MAX_VARIABLES {
            break;
        }
    }
    if edits.is_empty() {
        return Ok((None, vec![]));
    }
    Ok((apply(source, edits), changed))
}

fn drop_trailing_copies(source: &[char], name: &[char]) -> R<Text> {
    let Some(flow) = flow_of(source, name)? else { return Ok(source.to_vec()) };
    let clean = &flow.part.clean;
    let mut copies: BTreeSet<Text> = BTreeSet::new();
    for node in &flow.nodes {
        let t = &clean[node.start..node.end];
        if let Some(h) = assign(t) {
            let left = strip(gr(t, &h, 1));
            if gr(t, &h, 2) == ['='] && flow.names.contains(left) && field(gr(t, &h, 3))?.is_some() {
                copies.insert(left.to_vec());
            }
        }
    }
    let mut edits: Vec<Edit> = vec![];
    let call_re = re(&format!(r"\b({IDENT})\s*\("));
    let tail_re = re(&format!(r",\s*({IDENT})\s*\)$"));
    for node in &flow.nodes {
        let part = &clean[node.start..node.end];
        for call in call_re.find_all(part) {
            if NOT_CALLS.contains(&st(gr(part, &call, 1)).as_str()) {
                continue;
            }
            let open = node.start + call[1].unwrap() - 1;
            let Some(stop) = close(clean, open, '(', ')').filter(|&c| c != 0) else { continue };
            let region = &clean[open..stop];
            if let Some(tail) = tail_re.search(region, 0) {
                if copies.contains(gr(region, &tail, 1)) {
                    edits.push((open + tail[0].unwrap(), stop - 1, vec![]));
                }
            }
        }
    }
    Ok(if edits.is_empty() { source.to_vec() } else { edit(source, &edits) })
}

fn open_fences(text: &[char], name: &[char]) -> Text {
    match unfence(text, name) {
        Some(t) if !t.is_empty() => t,
        _ => text.to_vec(),
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let mut result: Vec<(String, Text)> = vec![];
    let (text, changed) = rewrite(source, name, None)?;
    if let Some(t) = text {
        if !t.is_empty() && t != source {
            result.push((FAMILY.into(), open_fences(&t, name)));
        }
    }
    let dropped = drop_trailing_copies(source, name)?;
    if dropped != source {
        if let (Some(a), _) = rewrite(&dropped, name, None)? {
            if !a.is_empty() {
                result.insert(0, (ARITY_FAMILY.into(), open_fences(&a, name)));
            }
        }
    }
    if changed.len() > 1 {
        for variable in &changed {
            if let (Some(single), _) = rewrite(source, name, Some(variable))? {
                if !single.is_empty() && result.iter().all(|(_, o)| single != *o) {
                    result.push((FAMILY.into(), single));
                }
            }
        }
    }
    let _ = finditer;
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_copy_reread.variants" => {
            let (source, name, asm) = (text(a[0]), text(a[1]), text(a.get(2).copied().unwrap_or("")));
            Some(variants(&source, &name).map_or("ni".into(), |mut v| {
                v.retain(|(_, child)| super::call_slots::keeps(&source, child, &name, &asm));
                list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))
            }))
        }
        _ => None,
    }
}
