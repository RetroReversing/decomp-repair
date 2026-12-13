//! indexed_base_records.py: `M2C_FIELD(base, T *, i * STRIDE + k)` accesses off one object, written as members of a
//! record array. Complete (arguments for which Python raises, e.g. `int('010', 0)` or a zero stride, answer `ni`).
use super::c_scan::close;
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, re, re_m, slice, group};
use super::wave13_c_util::*;
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::scan::py_isspace;

const FAMILY: &str = "indexed_base_records";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const LIMIT: usize = 6;

fn size_of(t: &str) -> Option<i128> {
    Some(match t { "s8" | "u8" | "char" => 1, "s16" | "u16" => 2, "s32" | "u32" | "f32" | "int" | "M2C_UNK" => 4, _ => return None })
}

#[derive(Clone, PartialEq)]
enum Index { Absent, Bad, At(Text) }

struct Access { start: usize, end: usize, base: Text, member: Text, size: i128, index: Index, stride: Option<i128>, offset: i128 }

fn accesses(clean: &[char], opening: usize, end: usize) -> R<Vec<Access>> {
    let field = re(&format!(r"\bM2C_FIELD\(\s*((?&)\s*{ID}|{ID})\s*,\s*({ID})\s*(\*+)\s*,"));
    let mut found = vec![];
    for hit in finditer(&field, clean, opening, end) {
        let start = hit[0].unwrap();
        let paren = clean[start..].iter().position(|&c| c == '(').map(|p| start + p).ok_or(())?;
        let stop = match close(clean, paren as isize, &cs("("), &cs(")")) { Some(s) if s >= 0 => s as usize, _ => continue };
        let after = stop + 1;
        let offset = strip(slice(clean, hit[1].unwrap(), stop));
        let stars = g(clean, &hit, 3).len();
        let ty = txt(g(clean, &hit, 2));
        let (member, size) = if stars > 1 { (cs("void *"), 4) } else {
            match size_of(&ty) { Some(s) => (cs(&ty), s), None => continue }
        };
        let base: Text = g(clean, &hit, 1).iter().copied().filter(|&c| !py_isspace(c)).collect();
        if full(NUM, offset).is_some() {
            found.push(Access { start, end: after, base, member, size, index: Index::Absent, stride: None, offset: num(offset)? });
        } else if let Some(t) = full(&format!(r"({ID}|\(\s*{ID}\s*[-+]\s*1\s*\))\s*\*\s*({NUM})(?:\s*\+\s*({NUM}))?"), offset) {
            let idx = g(offset, &t, 1);
            let index = if idx[0] == '(' { strip(&idx[1..idx.len() - 1]).to_vec() } else { idx.to_vec() };
            let k = match go(offset, &t, 3) { Some(k) => num(k)?, None => 0 };
            found.push(Access { start, end: after, base, member, size, index: Index::At(index), stride: Some(num(g(offset, &t, 2))?), offset: k });
        } else {
            found.push(Access { start, end: after, base, member, size, index: Index::Bad, stride: None, offset: 0 });
        }
    }
    Ok(found)
}

struct Alias { object: Text, spans: Vec<(usize, usize)> }

fn aliases(clean: &[char], opening: usize, end: usize, acc: &[Access]) -> Vec<(Text, Alias)> {
    let mut out: Vec<(Text, Alias)> = vec![];
    let mut names: Vec<&Text> = vec![];
    for a in acc { if a.base.first() != Some(&'&') && !names.contains(&&a.base) { names.push(&a.base); } }
    let region = slice(clean, opening, end);
    for name in names {
        let n = txt(&escape(name));
        let sets = re_m(&format!(r"^[ \t]*{n}[ \t]*=[ \t]*&[ \t]*({ID})[ \t]*;[ \t]*\n")).find_all(region);
        let declared = re_m(&format!(r"^[ \t]*{ID}[ \t]*\*[ \t]*{n}[ \t]*;[ \t]*\n")).search(region, 0);
        let Some(declared) = declared else { continue };
        if sets.is_empty() { continue; }
        let mut objs: Vec<&[char]> = vec![];
        for s in &sets { let o = g(region, s, 1); if !objs.contains(&o) { objs.push(o); } }
        if objs.len() != 1 { continue; }
        let uses = re(&format!(r"(?<![\w.>]){n}\b")).find_all(region).len();
        if uses != sets.len() + 1 + acc.iter().filter(|a| a.base == *name).count() { continue; }
        let mut spans: Vec<(usize, usize)> = sets.iter().map(|s| (opening + s[0].unwrap(), opening + s[1].unwrap())).collect();
        spans.push((opening + declared[0].unwrap(), opening + declared[1].unwrap()));
        out.push((name.clone(), Alias { object: g(region, &sets[0], 1).to_vec(), spans }));
    }
    out
}

struct Planned { stride: i128, members: Vec<(i128, (Text, i128))>, rewrites: Vec<(usize, usize, Text, i128, Text)>, drop: Vec<(usize, usize)> }

fn plan(clean: &[char], opening: usize, end: usize) -> R<Vec<(Text, Planned)>> {
    let acc = accesses(clean, opening, end)?;
    let al = aliases(clean, opening, end, &acc);
    let mut grouped: Vec<(Text, Vec<&Access>)> = vec![];
    for a in &acc {
        let target: Option<Text> = if a.base.first() == Some(&'&') { Some(a.base[1..].to_vec()) }
            else { al.iter().find(|(n, _)| *n == a.base).map(|(_, i)| i.object.clone()) };
        if let Some(t) = target {
            if t.is_empty() { continue; }
            match grouped.iter_mut().find(|(k, _)| *k == t) { Some((_, v)) => v.push(a), None => grouped.push((t, vec![a])) }
        }
    }
    let mut out = vec![];
    for (target, group_) in grouped {
        let mut strides: Vec<i128> = vec![];
        for a in &group_ { if let Some(s) = a.stride { if !strides.contains(&s) { strides.push(s); } } }
        if strides.len() != 1 || group_.iter().any(|a| a.index == Index::Bad) { continue; }
        let stride = strides[0];
        let bases: Vec<&Text> = group_.iter().map(|a| &a.base).collect();
        if al.iter().any(|(name, info)| info.object == target && !bases.contains(&name)) { continue; }
        let mut members: Vec<(i128, (Text, i128))> = vec![];
        let mut rewrites = vec![];
        let mut good = true;
        for a in &group_ {
            let (index, offset) = match &a.index {
                Index::Absent => { if stride == 0 { return Err(()); } (cs(&(a.offset.div_euclid(stride)).to_string()), a.offset.rem_euclid(stride)) }
                Index::At(i) => (i.clone(), a.offset),
                Index::Bad => unreachable!(),
            };
            good = good && offset + a.size <= stride && offset % a.size == 0;
            let kind_size = match members.iter().find(|(o, _)| *o == offset) {
                Some((_, k)) => k.1,
                None => { members.push((offset, (a.member.clone(), a.size))); a.size }
            };
            good = good && kind_size == a.size;
            rewrites.push((a.start, a.end, index, offset, a.member.clone()));
        }
        members.sort_by_key(|m| m.0);
        if !good || members.windows(2).any(|w| w[0].0 + (w[0].1).1 > w[1].0) { continue; }
        let drop = al.iter().filter(|(_, i)| i.object == target).flat_map(|(_, i)| i.spans.clone()).collect();
        out.push((target, Planned { stride, members, rewrites, drop }));
    }
    Ok(out)
}

fn record(tag: &[char], members: &[(i128, (Text, i128))], stride: i128) -> Text {
    let mut lines: Vec<String> = vec![];
    let mut at = 0i128;
    for (offset, (member, size)) in members {
        if *offset > at { lines.push(format!("    char pad{:X}[0x{:X}];", at, offset - at)); }
        let space = if member.last() == Some(&'*') { "" } else { " " };
        lines.push(format!("    {}{}m{:X};", txt(member), space, offset));
        at = offset + size;
    }
    if stride > at { lines.push(format!("    char pad{:X}[0x{:X}];", at, stride - at)); }
    cs(&format!("typedef struct {{\n{}\n}} {};\n", lines.join("\n"), txt(tag)))
}

/// `_block_local`: (span of the local's type, bytes) when `target` is a local block of one array.
fn block_local(source: &[char], clean: &[char], opening: usize, end: usize, target: &[char]) -> R<Option<((usize, usize), i128)>> {
    let region = slice(clean, opening, end);
    let t = txt(&escape(target));
    let Some(d) = re_m(&format!(r"^[ \t]*({ID})[ \t]+{t}[ \t]*;[ \t]*\n")).search(region, 0) else { return Ok(None) };
    let ty = txt(&escape(g(region, &d, 1)));
    let Some(b) = re(&format!(r"typedef[ \t]+struct[ \t]*\{{[ \t]*({ID})[ \t]+{ID}\[({NUM})\];[ \t]*\}}[ \t]*{ty}[ \t]*;")).search(source, 0) else { return Ok(None) };
    let Some(size) = size_of(&txt(g(source, &b, 1))) else { return Ok(None) };
    Ok(Some(((opening + d[2].unwrap(), opening + d[3].unwrap()), num(g(source, &b, 2))? * size)))
}

fn head_re(name: &[char]) -> crate::pyre::Regex {
    re_m(&format!(r"^[^\n;]*\b{}\s*\([^;{{}}]*\)\s*\{{", txt(&escape(name))))
}

struct Span { start: usize, end: usize, name: Text, opening: usize }

fn apply(source: &[char], span: &Span, planned: &[(Text, Planned)], chosen: &[Text], declare: bool) -> R<Option<Text>> {
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let (mut typedefs, mut arrays): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
    for target in chosen {
        let p = &planned.iter().find(|(t, _)| t == target).unwrap().1;
        let tag = cs(&format!("__repair_row_{}", txt(target)));
        typedefs.push(record(&tag, &p.members, p.stride));
        let ext = re_m(&format!(r"^extern[ \t]+{ID}[ \t]+{}[ \t]*;[ \t]*\n", txt(&escape(target)))).search(slice(source, 0, span.start), 0);
        if declare {
            if let Some(e) = ext { arrays.push(target.clone()); edits.push((e[0].unwrap(), e[1].unwrap(), vec![])); }
        }
        let mut rows = if arrays.contains(target) { target.clone() } else { cs(&format!("(({} *) &{})", txt(&tag), txt(target))) };
        if let Some((at, bytes)) = block_local(source, &blank(source), span.opening, span.end, target)? {
            if bytes % p.stride == 0 {
                typedefs.push(cs(&format!("typedef struct {{ {} e[0x{:X}]; }} {}_table;\n", txt(&tag), bytes / p.stride, txt(&tag))));
                edits.push((at.0, at.1, cs(&format!("{}_table", txt(&tag)))));
                rows = cs(&format!("{}.e", txt(target)));
            }
        }
        for (start, stop, index, offset, member) in &p.rewrites {
            let mut text = format!("{}[{}].m{:X}", txt(&rows), txt(index), offset);
            let first = &p.members.iter().find(|m| m.0 == *offset).unwrap().1 .0;
            if member != first && (txt(member) == "f32" || txt(first) == "f32") {
                text = format!("*({} *) &{}", txt(member), text);
            }
            edits.push((*start, *stop, cs(&text)));
        }
        for (a, b) in &p.drop { edits.push((*a, *b, vec![])); }
    }
    edits.sort();
    if edits.windows(2).any(|w| w[0].1 > w[1].0) { return Ok(None); }
    let mut text = source.to_vec();
    for (a, b, new) in edits.iter().rev() {
        let mut t = slice(&text, 0, *a).to_vec();
        t.extend_from_slice(new);
        t.extend_from_slice(&text[(*b).min(text.len())..]);
        text = t;
    }
    if head_re(&span.name).search(&blank(&text), 0).is_none() { return Ok(None); }
    for target in chosen {
        if arrays.contains(target) {
            text = super::csource::sub(&re(&format!(r"(?&)\s*{}\b(?!\s*\[)", txt(&escape(target)))), &text, target);
        }
    }
    let Some(head) = head_re(&span.name).search(&blank(&text), 0) else { return Ok(None) };
    let mut declarations: Text = typedefs.concat();
    for t in &arrays { declarations.extend(cs(&format!("extern __repair_row_{} {}[];\n", txt(t), txt(t)))); }
    let at = head[0].unwrap();
    let mut out = text[..at].to_vec();
    out.extend(declarations);
    out.extend_from_slice(&text[at..]);
    Ok(Some(out))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    if !has(source, "M2C_FIELD(") || has(source, "__repair_row_") { return Ok(vec![]); }
    let clean = blank(source);
    let Some(opening) = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| span.0 + p) else { return Ok(vec![]) };
    let planned = plan(&clean, opening, span.1)?;
    if planned.is_empty() { return Ok(vec![]); }
    let sp = Span { start: span.0, end: span.1, name: name.to_vec(), opening };
    let targets: Vec<Text> = planned.iter().map(|(t, _)| t.clone()).collect();
    let mut choices = vec![targets.clone()];
    if targets.len() > 1 { choices.extend(targets.iter().map(|t| vec![t.clone()])); }
    let mut out: Vec<(Text, Text)> = vec![];
    for declare in [true, false] {
        for chosen in &choices {
            if let Some(text) = apply(source, &sp, &planned, chosen, declare)? {
                if !text.is_empty() && !out.iter().any(|(_, t)| *t == text) { out.push((cs(FAMILY), text)); }
            }
        }
    }
    out.truncate(LIMIT);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indexed_base_records.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            Err(()) => "ni".into(),
        }),
        _ => None,
    }
}
