//! split_store_chain.py: the temporaries m2c splits a chained assignment (and a compound update) into, written back (scattered
//! and expression store chains, staged field compounds, dead-value chains, member re-reads, fences opened).
//! Complete; `Err(())` (answered `ni`) only where the Python raises (an offset `int(text, 0)` rejects or that exceeds 128 bits).
use super::csource::{blank, find};
use super::line_scan::mentions;
use super::pattern_repairs::{close, finditer, re, re_m, rstrip, slice};
use super::scaffold_strip::unfence;
use super::wave3_m_util::{fullmatch, grp, int0, strip, sub, Caps};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Place = (Text, i128, i128);

const SCATTERED: &str = "scattered_store_chain";
const EXPRESSION: &str = "expression_store_chain";
const COMPOUND: &str = "staged_field_compound";
const REREAD: &str = "member_reread_local";
const TOGETHER: &str = "split_store_chain";
const DEAD: &str = "dead_value_store_chain";
const LIMIT: usize = 11;

const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn ee(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn full(p: &str, t: &[char]) -> bool {
    fullmatch(&[&cs(p)], 0, t).is_some()
}

fn access_re() -> Regex {
    re(&format!(
        r"\*\s*\(\s*(?P<type>\w+)\s*\*\s*\)\s*\(\s*\(\s*(?:char|s8|u8)\s*\*\s*\)\s*(?:\(\s*(?P<paren>{IDENT})\s*\)|(?P<base>{IDENT}))\s*\+\s*(?P<offset>{NUMBER})\s*\)|M2C_FIELD\s*\(\s*(?P<mbase>{IDENT})\s*,\s*(?P<mtype>\w+)\s*\*\s*,\s*(?P<moffset>{NUMBER})\s*\)"
    ))
}
fn access_full(t: &[char]) -> Option<Caps> {
    let r = re(&format!(
        r"(?:\*\s*\(\s*(?P<type>\w+)\s*\*\s*\)\s*\(\s*\(\s*(?:char|s8|u8)\s*\*\s*\)\s*(?:\(\s*(?P<paren>{IDENT})\s*\)|(?P<base>{IDENT}))\s*\+\s*(?P<offset>{NUMBER})\s*\)|M2C_FIELD\s*\(\s*(?P<mbase>{IDENT})\s*,\s*(?P<mtype>\w+)\s*\*\s*,\s*(?P<moffset>{NUMBER})\s*\))\Z"
    ));
    r.match_at(t, 0)
}

fn width_of(kind: &[char]) -> Option<i128> {
    match st(kind).as_str() {
        "s8" | "u8" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "int" | "f32" | "float" => Some(4),
        _ => None,
    }
}

fn to_i(t: &[char]) -> R<i128> {
    match int0(t)? {
        Some(v) if v <= i128::MAX as u128 => Ok(v as i128),
        _ => Err(()),
    }
}

/// `_hit(match)` over the capture list of an `ACCESS` match (names from `ACCESS`).
fn hit(text: &[char], c: &Caps, names: &std::collections::HashMap<String, usize>) -> R<Option<Place>> {
    let g = |n: &str| grp(text, c, names[n]);
    let kind = g("type").or_else(|| g("mtype")).unwrap();
    let Some(width) = width_of(kind) else { return Ok(None) };
    let base = g("paren").or_else(|| g("base")).or_else(|| g("mbase")).unwrap();
    let off = g("offset").or_else(|| g("moffset")).unwrap();
    Ok(Some((base.to_vec(), to_i(off)?, width)))
}

fn other_memory(t: &[char]) -> bool {
    re(r"->|\[|\.\s*[A-Za-z_]|\*\s*\(|(?:^|[=(,+\-*/&|^~!<>?:])\s*\*\s*[A-Za-z_]|&\s*[A-Za-z_(]|\+\+|--").search(t, 0).is_some()
}
fn call_in(t: &[char]) -> bool {
    re(&format!(r"\b(?!M2C_FIELD\b|sizeof\b){IDENT}\s*\(")).search(t, 0).is_some()
}

fn unwrap(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && close(&t, 0, '(', ')') == Some(t.len()) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

/// `_accesses(text)`: `None` when one can't be read.
fn accesses(text: &[char]) -> R<Option<Vec<Place>>> {
    let r = access_re();
    let mut found = vec![];
    for c in finditer(&r, text, 0, text.len()) {
        match hit(text, &c, &r.names)? {
            Some(p) => found.push(p),
            None => return Ok(None),
        }
    }
    let rest = sub(&r, &cs(" v "), text, 0);
    Ok(if other_memory(&rest) || call_in(&rest) { None } else { Some(found) })
}

/// `_place(text)`: the member an lvalue is.
fn place(text: &[char]) -> R<Option<Place>> {
    let u = unwrap(text);
    let r = access_re();
    match access_full(&u) {
        Some(c) => hit(&u, &c, &r.names),
        None => Ok(None),
    }
}

fn overlap(a: &Place, b: &Place) -> bool {
    a.1 < b.1 + b.2 && b.1 < a.1 + a.2
}

#[derive(Clone)]
struct Parsed {
    lhs: (Text, usize, usize),
    op: (Text, usize, usize),
    rhs: (Text, usize, usize),
}
type Line = (usize, usize, Option<Parsed>);

/// The function's lines, parsed: `variants` asks for them for the same text up to six times (each scattered and expression
/// pass, on the source and on the chained texts), and parsing every line is most of this module's time. Remembered per thread for
/// the last few texts; a hit compares the whole text and name.
fn statements(source: &[char], name: &[char]) -> R<Vec<Line>> {
    thread_local! {
        static PARSED: std::cell::RefCell<Vec<(Text, Text, Vec<Line>)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    if let Some(hit) = PARSED.with(|p| p.borrow().iter().find(|(t, n, _)| t[..] == *source && n[..] == *name).map(|e| e.2.clone())) {
        return Ok(hit);
    }
    let lines = parse_statements(source, name)?;
    PARSED.with(|p| {
        let mut p = p.borrow_mut();
        if p.len() >= 8 {
            p.remove(0);
        }
        p.push((source.to_vec(), name.to_vec(), lines.clone()));
    });
    Ok(lines)
}

fn parse_statements(source: &[char], name: &[char]) -> R<Vec<Line>> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    if re_m(r"\bvolatile\b|(?m:^\s*#)").search(slice(&clean, span.0, span.1), 0).is_some() {
        return Ok(vec![]);
    }
    let mut position = match clean[span.0..].iter().position(|&c| c == '{') {
        Some(p) => span.0 + p + 1,
        None => 0,
    };
    let mut found: Vec<Line> = vec![];
    let line_re = re(r"(?:[ \t]*(?P<lhs>[^;{}=]+?)\s*(?P<op>(?:[-+*/%&|^]|<<|>>)?=)(?!=)\s*(?P<rhs>[^;{}]+);[ \t]*)\Z");
    let control = re(r"\b(?:if|else|for|while|switch|return|goto|break|continue|case|default|do|asm|__asm__)\b");
    while 0 < position && position < span.1 {
        let end = match clean[position..].iter().position(|&c| c == '\n') {
            Some(p) => position + p + 1,
            None => clean.len(),
        };
        let mut text = clean[position..end].to_vec();
        if text.last() == Some(&'\n') {
            text.pop();
        }
        let mut parsed = None;
        if let Some(c) = line_re.match_at(&text, 0) {
            if control.search(&text, 0).is_none() && accesses(&text)?.is_some() {
                let key = |n: &str| {
                    let k = line_re.names[n];
                    (text[c[2 * k].unwrap()..c[2 * k + 1].unwrap()].to_vec(), position + c[2 * k].unwrap(), position + c[2 * k + 1].unwrap())
                };
                parsed = Some(Parsed { lhs: key("lhs"), op: key("op"), rhs: key("rhs") });
            }
        }
        found.push((position, end, parsed));
        position = end;
    }
    Ok(found)
}

fn passes(parsed: &Option<Parsed>, moved: &[Place]) -> R<bool> {
    let Some(p) = parsed else { return Ok(false) };
    if strip(&p.lhs.0) == &moved[0].0[..] {
        return Ok(false);
    }
    let text = cs(&format!("{} {} {}", st(&p.lhs.0), st(&p.op.0), st(&p.rhs.0)));
    let acc = accesses(&text)?.ok_or(())?;
    Ok(acc.iter().all(|a| a.0 == moved[0].0 && !moved.iter().any(|m| overlap(a, m))))
}

fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut sorted = edits.to_vec();
    sorted.sort();
    sorted.reverse();
    let mut s = source.to_vec();
    for (a, b, t) in sorted {
        let n = s.len();
        s = [&s[..a.min(n)], &t[..], &s[b.min(n)..]].concat();
    }
    s
}

fn indent(source: &[char], start: usize) -> Text {
    let rest = &source[start..];
    let n = rest.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    rest[..n].to_vec()
}

fn chain(targets: &[Text], value: &[char]) -> Text {
    let mut parts: Vec<Text> = targets.iter().rev().cloned().collect();
    parts.push(value.to_vec());
    let mut out = vec![];
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            out.extend(cs(" = "));
        }
        out.extend_from_slice(p);
    }
    out.extend(cs(";\n"));
    out
}

fn compatible(places: &[Place]) -> bool {
    let mut keys: Vec<(&Text, i128)> = vec![];
    for p in places {
        if !keys.contains(&(&p.0, p.2)) {
            keys.push((&p.0, p.2));
        }
    }
    keys.len() == 1 && !(0..places.len()).any(|i| (i + 1..places.len()).any(|j| overlap(&places[i], &places[j])))
}

fn count_uses(text: &[char], local: &[char]) -> usize {
    re(&format!(r"(?<![\w.>]){}\b", ee(local))).find_all(text).len()
}

fn stored(parsed: &Option<Parsed>) -> R<Option<Text>> {
    let Some(p) = parsed else { return Ok(None) };
    if p.op.0 != cs("=") || place(&p.lhs.0)?.is_none() {
        return Ok(None);
    }
    let v = unwrap(&p.rhs.0);
    let r = re(&format!(r"(?:\(\s*(?:s8|u8|s16|u16|s32|u32)\s*\)\s*)?(?P<name>{IDENT})\Z"));
    let r2 = super::rx(&[&cs("(?:"), &cs(&format!(r"(?:\(\s*(?:s8|u8|s16|u16|s32|u32)\s*\)\s*)?(?P<name>{IDENT})")), &cs(r")\Z")], 0);
    let _ = r;
    Ok(r2.match_at(&v, 0).map(|c| grp(&v, &c, r2.names["name"]).unwrap().to_vec()))
}

fn scattered(source: &[char], name: &[char], inline: bool) -> R<Text> {
    let lines = statements(source, name)?;
    let clean = blank(source);
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    for index in 0..lines.len() {
        let (start, _, parsed) = &lines[index];
        let Some(local) = stored(parsed)? else { continue };
        if taken.contains(&index) {
            continue;
        }
        let parsed = parsed.as_ref().unwrap();
        let mut places = vec![place(&parsed.lhs.0)?.unwrap()];
        let mut sites = vec![index];
        for later in index + 1..lines.len() {
            let Some(other) = &lines[later].2 else { break };
            if full(&format!(r"\s*{}\s*", ee(&local)), &other.lhs.0) {
                break;
            }
            let pl = if stored(&lines[later].2)? == Some(local.clone()) { place(&other.lhs.0)? } else { None };
            if let Some(pl) = pl {
                let mut all = places.clone();
                all.push(pl.clone());
                if compatible(&all) {
                    let mut ok = true;
                    for i in index + 1..later {
                        if sites.contains(&i) {
                            continue;
                        }
                        if !passes(&lines[i].2, &[pl.clone()])? {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        places.push(pl);
                        sites.push(later);
                    }
                }
            }
        }
        if sites.len() < 2 {
            continue;
        }
        let targets: Vec<Text> = sites.iter().map(|&i| { let l = &lines[i].2.as_ref().unwrap().lhs; source[l.1..l.2].to_vec() }).collect();
        let mut value = source[parsed.rhs.1..parsed.rhs.2].to_vec();
        let mut remove: Vec<(usize, usize, Text)> = vec![];
        if inline && index > 0 {
            let (bs, be, before) = &lines[index - 1];
            let sp = find(source, name).unwrap();
            let uses = count_uses(slice(&clean, sp.0, sp.1), &local);
            if let Some(b) = before {
                if b.op.0 == cs("=") && strip(&b.lhs.0) == &local[..] && uses == sites.len() + 2 {
                    value = source[b.rhs.1..b.rhs.2].to_vec();
                    remove = vec![(*bs, *be, vec![])];
                }
            }
        }
        if inline && remove.is_empty() {
            continue;
        }
        taken.extend(sites.iter().copied());
        edits.extend(remove);
        let mut text = indent(source, *start);
        text.extend(chain(&targets, &value));
        edits.push((*start, lines[index].1, text));
        for &i in &sites[1..] {
            edits.push((lines[i].0, lines[i].1, vec![]));
        }
    }
    Ok(apply(source, &edits))
}

fn norm(t: &[char]) -> Text {
    let mut out = vec![];
    for w in t.split(|c| crate::scan::py_isspace(*c)).filter(|x| !x.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn expression(source: &[char], name: &[char]) -> R<Text> {
    let lines = statements(source, name)?;
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut index = 0;
    while index < lines.len() {
        let (start, _, parsed) = &lines[index];
        index += 1;
        let Some(parsed) = parsed else { continue };
        if parsed.op.0 != cs("=") || place(&parsed.lhs.0)?.is_none() {
            continue;
        }
        let value = unwrap(&parsed.rhs.0);
        if full(&format!(r"-?\s*(?:{IDENT}|{NUMBER}[uUfF]?)"), &value) {
            continue;
        }
        let mut group = vec![index - 1];
        while index < lines.len() {
            let Some(other) = &lines[index].2 else { break };
            if !(other.op.0 == cs("=") && place(&other.lhs.0)?.is_some() && norm(&unwrap(&other.rhs.0)) == norm(&value)) {
                break;
            }
            group.push(index);
            index += 1;
        }
        if group.len() < 2 {
            continue;
        }
        let mut places = vec![];
        for &g in &group {
            places.push(place(&lines[g].2.as_ref().unwrap().lhs.0)?.unwrap());
        }
        if !compatible(&places) {
            continue;
        }
        let acc = accesses(&value)?.ok_or(())?;
        if acc.iter().any(|a| a.0 != places[0].0 || places.iter().any(|p| overlap(a, p))) {
            continue;
        }
        let targets: Vec<Text> = group.iter().map(|&g| { let l = &lines[g].2.as_ref().unwrap().lhs; source[l.1..l.2].to_vec() }).collect();
        let mut text = indent(source, *start);
        text.extend(chain(&targets, &source[parsed.rhs.1..parsed.rhs.2]));
        edits.push((*start, lines[*group.last().unwrap()].1, text));
    }
    Ok(apply(source, &edits))
}

fn compound(source: &[char], name: &[char]) -> R<Text> {
    let lines = statements(source, name)?;
    let Some(span) = find(source, name) else { return Ok(source.to_vec()) };
    let clean = blank(source);
    for index in 0..lines.len().saturating_sub(1) {
        let (start, _, first) = &lines[index];
        let (_, store_end, second) = &lines[index + 1];
        let (Some(first), Some(second)) = (first, second) else { continue };
        if first.op.0 != cs("=") || second.op.0 != cs("=") {
            continue;
        }
        let local = strip(&first.lhs.0).to_vec();
        let pl = place(&second.lhs.0)?;
        if !full(IDENT, &local) {
            continue;
        }
        let Some(pl) = pl else { continue };
        if pl.2 != 4 || strip(&second.rhs.0) != &local[..] {
            continue;
        }
        let ur = unwrap(&first.rhs.0);
        let vr = super::rx(&[&cs("(?:"), &cs(&format!(r"(?P<field>.+?)\s*(?P<op>[-+*&|^])\s*(?P<step>{NUMBER})")), &cs(r")\Z")], 0);
        let Some(vc) = vr.match_at(&ur, 0) else { continue };
        let (field, vop, step) = (
            grp(&ur, &vc, vr.names["field"]).unwrap().to_vec(),
            grp(&ur, &vc, vr.names["op"]).unwrap().to_vec(),
            grp(&ur, &vc, vr.names["step"]).unwrap().to_vec(),
        );
        let Some(fp) = place(&field)? else { continue };
        if (fp.0.clone(), fp.1) != (pl.0.clone(), pl.1) {
            continue;
        }
        if re(&format!(r"\b(?:s32|u32|int)\s+{}\s*;", ee(&local))).search(slice(&clean, span.0, span.1), 0).is_none() {
            continue;
        }
        let mut reads: Vec<(usize, usize)> = vec![];
        let mut last = index + 1;
        for later in index + 2..lines.len() {
            let item = &lines[later];
            let Some(parsed) = &item.2 else { break };
            if strip(&parsed.lhs.0) == &local[..] {
                break;
            }
            for m in re(&format!(r"(?<![\w.>]){}\b", ee(&local))).find_all(slice(&clean, item.0, item.1)) {
                reads.push((item.0 + m[0].unwrap(), item.0 + m[1].unwrap()));
            }
            last = later;
            let written = place(&parsed.lhs.0)?;
            if let Some(w) = written {
                if w.0 != pl.0 || overlap(&w, &pl) {
                    break;
                }
            }
        }
        let used = count_uses(slice(&clean, span.0, span.1), &local);
        let stopped = if last + 1 < lines.len() { lines[last + 1].2.as_ref() } else { None };
        let redefined = stopped.map_or(false, |s| strip(&s.lhs.0) == &local[..]);
        if used != reads.len() + 3 && !redefined {
            continue;
        }
        let member = unwrap(&source[second.lhs.1..second.lhs.2]);
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut head = indent(source, *start);
        head.extend(cs(&format!("({}) {}= {};\n", st(&member), st(&vop), st(&step))));
        edits.push((*start, *store_end, head));
        for (a, b) in reads {
            edits.push((a, b, cs(&format!("({})", st(&member)))));
        }
        return compound(&apply(source, &edits), name);
    }
    Ok(source.to_vec())
}

fn reread(source: &[char], name: &[char]) -> R<Text> {
    let lines = statements(source, name)?;
    let Some(span) = find(source, name) else { return Ok(source.to_vec()) };
    let clean = blank(source);
    let acc = access_re();
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut taken: Vec<usize> = vec![];
    for index in 0..lines.len() {
        let Some(parsed) = &lines[index].2 else { continue };
        if parsed.op.0 != cs("=") || !full(IDENT, strip(&parsed.lhs.0)) {
            continue;
        }
        let local = strip(&parsed.lhs.0).to_vec();
        let pl = place(&parsed.rhs.0)?;
        let declared = re(&format!(r"\b(s16|u16|s32|u32|int|s8|u8)\s+{}\s*;", ee(&local))).search(slice(&clean, span.0, span.1), 0);
        let Some(pl) = pl else { continue };
        let Some(declared) = declared else { continue };
        let region = slice(&clean, span.0, span.1);
        let w = width_of(&region[declared[2].unwrap()..declared[3].unwrap()]).unwrap();
        if w < pl.2 {
            continue;
        }
        let member = norm(&unwrap(&parsed.rhs.0));
        for later in index + 1..lines.len() {
            let Some(item) = &lines[later].2 else { break };
            let l = strip(&item.lhs.0);
            if l == &local[..] || l == &pl.0[..] {
                break;
            }
            for m in finditer(&acc, &clean, item.rhs.1, item.rhs.2) {
                let (ms, me) = (m[0].unwrap(), m[1].unwrap());
                if norm(&source[ms..me]) == member && !taken.contains(&ms) {
                    taken.push(ms);
                    edits.push((ms, me, local.clone()));
                }
            }
            if let Some(wr) = place(&item.lhs.0)? {
                if wr.0 != pl.0 || overlap(&wr, &pl) {
                    break;
                }
            }
        }
    }
    Ok(apply(source, &edits))
}

fn in_loop(clean: &[char], opening: usize, position: usize) -> bool {
    let mut stack: Vec<bool> = vec![];
    let region = slice(clean, opening, position);
    for (i, &c) in region.iter().enumerate() {
        if c == '{' {
            let head = rstrip(&clean[opening..opening + i]).to_vec();
            let mut looped = re(r"\bdo$").search(&head, 0).is_some();
            if head.last() == Some(&')') {
                let (mut depth, mut at) = (0i32, head.len());
                while at > 0 {
                    at -= 1;
                    depth += (head[at] == ')') as i32 - (head[at] == '(') as i32;
                    if depth == 0 {
                        break;
                    }
                }
                looped = re(r"\b(?:for|while)\s*$").search(&head[..at], 0).is_some();
            }
            stack.push(looped);
        } else if c == '}' {
            stack.pop();
        }
    }
    stack.iter().any(|&b| b)
}

fn dead_value(source: &[char], name: &[char]) -> R<Text> {
    let lines = statements(source, name)?;
    let Some(span) = find(source, name) else { return Ok(source.to_vec()) };
    let clean = blank(source);
    let opening = span.0 + clean[span.0..].iter().position(|&c| c == '{').unwrap_or(0);
    let has_open = clean[span.0..].iter().any(|&c| c == '{');
    let _ = has_open;
    for index in 1..lines.len().saturating_sub(1) {
        let Some(parsed) = &lines[index].2 else { continue };
        if parsed.op.0 != cs("=") || place(&parsed.lhs.0)?.is_none() {
            continue;
        }
        let local = strip(&parsed.rhs.0).to_vec();
        if !full(IDENT, &local) {
            continue;
        }
        let mut places: Vec<Place> = vec![];
        let mut last = index;
        while last < lines.len() {
            let Some(item) = &lines[last].2 else { break };
            if !(item.op.0 == cs("=") && strip(&item.rhs.0) == &local[..] && place(&item.lhs.0)?.is_some()) {
                break;
            }
            places.push(place(&item.lhs.0)?.unwrap());
            last += 1;
        }
        if places.len() < 2 || !compatible(&places) || places[0].2 != 4 || places.iter().any(|p| p.0 == local) {
            continue;
        }
        let l = ee(&local);
        if re(&format!(r"\b(?:s32|u32|int)\s+{l}\s*;")).search(slice(&clean, span.0, span.1), 0).is_none() {
            continue;
        }
        let mut at: isize = index as isize - 1;
        let mut moved: Vec<Text> = vec![];
        while at >= 0 {
            let line = &lines[at as usize];
            let text = strip(slice(&clean, line.0, line.1)).to_vec();
            if re(&format!(r"{l}\s*=(?!=)")).match_at(&text, 0).is_some() {
                break;
            }
            let o = super::rx(&[&cs("(?:"), &cs(&format!(r"({IDENT})\s*=(?!=)\s*([^;{{}}=]+);")), &cs(r")\Z")], 0);
            let other = o.match_at(&text, 0);
            let bad = match &other {
                None => true,
                Some(c) => {
                    let rhs = grp(&text, c, 2).unwrap();
                    mentions(&text, &local) || call_in(rhs) || re(r"\+\+|--").search(rhs, 0).is_some()
                }
            };
            if bad {
                at = -1;
                break;
            }
            moved.push(grp(&text, other.as_ref().unwrap(), 1).unwrap().to_vec());
            at -= 1;
        }
        if at < 0 {
            continue;
        }
        let at = at as usize;
        let dline = slice(&clean, lines[at].0, lines[at].1);
        let dr = super::rx(&[&cs("(?:"), &cs(&format!(r"[ \t]*{l}\s*=\s*(?P<value>[^;{{}}=]+);\s*")), &cs(r")\Z")], 0);
        let Some(dc) = dr.match_at(dline, 0) else { continue };
        let k = dr.names["value"];
        let (a, b) = (lines[at].0 + dc[2 * k].unwrap(), lines[at].0 + dc[2 * k + 1].unwrap());
        let value = clean[a..b].to_vec();
        if call_in(&value) || re(r"\+\+|--").search(&value, 0).is_some() || mentions(&value, &local) || moved.iter().any(|o| mentions(&value, o)) {
            continue;
        }
        if mentions(slice(&clean, lines[last - 1].1, span.1), &local) || in_loop(&clean, opening, lines[at].0) {
            continue;
        }
        if re(r"\bgoto\b").search(slice(&clean, opening, span.1), 0).is_some() {
            continue;
        }
        let targets: Vec<Text> = (index..last).map(|i| { let l = &lines[i].2.as_ref().unwrap().lhs; source[l.1..l.2].to_vec() }).collect();
        let mut text = indent(source, lines[index].0);
        text.extend(chain(&targets, &source[a..b]));
        let edits = vec![(lines[at].0, lines[at].1, vec![]), (lines[index].0, lines[last - 1].1, text)];
        return Ok(apply(source, &edits));
    }
    Ok(source.to_vec())
}

fn bare_blocks(source: &[char], name: &[char]) -> Text {
    let Some(span) = find(source, name) else { return source.to_vec() };
    let clean = blank(source);
    let block = re_m(r"^(?P<indent>[ \t]*)\{[ \t]*(?P<statement>[^{};\n]+;)[ \t]*\}[ \t]*$");
    let control = re(r"\b(?:if|else|for|while|switch|return|goto|break|continue|case|default|do|asm|__asm__)\b");
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for m in finditer(&block, &clean, span.0, span.1) {
        let k = |n: &str| block.names[n];
        let statement = grp(&clean, &m, k("statement")).unwrap();
        let before = rstrip(slice(&clean, span.0, m[0].unwrap()));
        let ends = matches!(before.last(), Some(';') | Some('{') | Some('}'));
        if !ends || control.search(statement, 0).is_some() || re(r"\s*[A-Za-z_]\w*[\s*]+[A-Za-z_]\w*\s*(?:\[|=(?!=)|;)").match_at(statement, 0).is_some() {
            continue;
        }
        let mut t = grp(&clean, &m, k("indent")).unwrap().to_vec();
        t.extend_from_slice(&source[m[2 * k("statement")].unwrap()..m[2 * k("statement") + 1].unwrap()]);
        edits.push((m[0].unwrap(), m[1].unwrap(), t));
    }
    apply(source, &edits)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(Text, Text)>> {
    let mut result: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut offer = |family: &str, text: Text, result: &mut Vec<(Text, Text)>| {
        if !seen.contains(&text) {
            seen.push(text.clone());
            result.push((cs(family), text));
        }
    };
    // Every step is a pure function of its text, and the three starting texts are often the same text (no fence to open, no bare
    // block): a deep search asks for these variants on every candidate it expands, and recomputing the chain for each start, each
    // `reread` setting and once more to offer it made this module a tenth of a Rust search's candidate generation. Cache by text.
    let mut chained: Vec<(Text, Text)> = vec![];
    let mut every = |text: &[char], reread_: bool| -> R<Text> {
        let t = match chained.iter().find(|(k, _)| k[..] == *text) {
            Some((_, v)) => v.clone(),
            None => {
                let t = scattered(text, name, true)?;
                let t = scattered(&t, name, false)?;
                let t = expression(&compound(&t, name)?, name)?;
                chained.push((text.to_vec(), t.clone()));
                t
            }
        };
        if reread_ { reread(&t, name) } else { Ok(t) }
    };
    let opened = unfence(source, name);
    let base = match &opened {
        Some(o) if !o.is_empty() => o.clone(),
        _ => source.to_vec(),
    };
    let plain = bare_blocks(&base, name);
    for reread_ in [true, false] {
        let texts: [Option<Text>; 3] = [Some(plain.clone()), opened.clone(), Some(source.to_vec())];
        for text in texts.iter() {
            let Some(text) = text else { continue };
            if text.is_empty() {
                continue;
            }
            let e = every(text, reread_)?;
            if e != *text {
                offer(TOGETHER, e, &mut result);
            }
        }
    }
    offer(SCATTERED, scattered(source, name, true)?, &mut result);
    offer(SCATTERED, scattered(source, name, false)?, &mut result);
    offer(EXPRESSION, expression(source, name)?, &mut result);
    offer(COMPOUND, compound(source, name)?, &mut result);
    offer(REREAD, reread(source, name)?, &mut result);
    result.truncate(LIMIT);
    offer(DEAD, dead_value(source, name)?, &mut result);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "split_store_chain.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    /// `variants` caches the chained text and the parsed lines per text; the answer is the same on a second call and for a
    /// text that differs from the remembered one.
    #[test]
    fn variants_repeat_and_differ_by_text() {
        let one = cs("void f(int *p, int v) {\n    int t;\n    t = v;\n    *(s32 *)((u8 *)p + 0) = t;\n    *(s32 *)((u8 *)p + 4) = t;\n}\n");
        let two = cs("void f(int *p, int v) {\n    int t;\n    t = v + 1;\n    *(s32 *)((u8 *)p + 0) = t;\n    *(s32 *)((u8 *)p + 4) = t;\n}\n");
        let name = cs("f");
        let a = variants(&one, &name);
        assert_eq!(variants(&one, &name), a);
        let b = variants(&two, &name);
        let spans = |l: R<Vec<Line>>| l.map(|v| v.iter().map(|(s, e, p)| (*s, *e, p.is_some())).collect::<Vec<_>>());
        assert_eq!(spans(parse_statements(&two, &name)), spans(statements(&two, &name)));
        if let (Ok(a), Ok(b)) = (&a, &b) {
            assert!(a.iter().zip(b.iter()).all(|(x, y)| x.1 != y.1));
        }
    }
}
