//! field_offsets.py: a donor's struct fields moved to where the target game has them (`pairs`, `from_pairs`, `variants`).
//! Answers `ni` (keep the Python) where Python's `int(text, 0)` meets a text this twin does not decide (a non-ASCII digit, a
//! value beyond 2**100), and for `variants`/`from_pairs` when an offset in the asm or a dimension is such a text.
use super::csource::splitlines;
use super::wave3_i_util::*;
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::HashMap;

type R<T> = Option<T>; // None: leave to Python

const SCALARS: &[(&str, i128)] = &[
    ("char", 1), ("signed char", 1), ("unsigned char", 1), ("u8", 1), ("s8", 1), ("uint8_t", 1), ("int8_t", 1), ("bool", 1),
    ("short", 2), ("signed short", 2), ("unsigned short", 2), ("short int", 2), ("unsigned short int", 2),
    ("u16", 2), ("s16", 2), ("uint16_t", 2), ("int16_t", 2),
    ("int", 4), ("signed int", 4), ("unsigned int", 4), ("unsigned", 4), ("signed", 4), ("long", 4), ("unsigned long", 4),
    ("long int", 4), ("unsigned long int", 4), ("u32", 4), ("s32", 4), ("uint32_t", 4), ("int32_t", 4), ("f32", 4), ("float", 4),
    ("size_t", 4), ("uintptr_t", 4), ("intptr_t", 4),
    ("long long", 8), ("unsigned long long", 8), ("u64", 8), ("s64", 8), ("uint64_t", 8), ("int64_t", 8), ("f64", 8), ("double", 8),
];
const LOAD_STORE: [u32; 21] = [32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 55, 63, 49, 53, 57, 61];

fn scalar(t: &[char]) -> Option<i128> {
    if t.is_empty() { return None; }
    SCALARS.iter().find(|(n, _)| cs(n).as_slice() == t).map(|(_, s)| *s)
}

fn hexs(v: i128) -> String { if v < 0 { format!("-{:X}", -v) } else { format!("{:X}", v) } }

/// Python `int(text, 0)`: `Some(Some(v))`, `Some(None)` = ValueError, `None` = a text this twin leaves to Python.
fn py_int0(t: &[char]) -> R<Option<i128>> {
    if t.iter().any(|c| !c.is_ascii()) { return None; }
    let (neg, body) = match t.first() { Some('-') => (true, &t[1..]), Some('+') => (false, &t[1..]), _ => (false, t) };
    let s: String = body.iter().collect();
    let low = s.to_ascii_lowercase();
    let (radix, digits) = if let Some(r) = low.strip_prefix("0x") { (16, r.to_string()) }
        else if let Some(r) = low.strip_prefix("0o") { (8, r.to_string()) }
        else if let Some(r) = low.strip_prefix("0b") { (2, r.to_string()) }
        else { (10, low.clone()) };
    let prefixed = radix != 10;
    // underscores: only single ones between digits (or right after a base prefix)
    let mut clean = String::new();
    let mut prev_digit = prefixed;
    let mut prev_us = false;
    for c in digits.chars() {
        if c == '_' {
            if prev_us || !prev_digit { return Some(None); }
            prev_us = true;
        } else if c.is_digit(radix) {
            clean.push(c);
            prev_digit = true;
            prev_us = false;
        } else {
            return Some(None);
        }
    }
    if clean.is_empty() || prev_us { return Some(None); }
    if radix == 10 && clean.len() > 1 && clean.starts_with('0') && clean.chars().any(|c| c != '0') { return Some(None); }
    let mut v: i128 = 0;
    for c in clean.chars() {
        v = v.checked_mul(radix as i128)?.checked_add(c.to_digit(radix).unwrap() as i128)?;
        if v > 1i128 << 100 { return None; }
    }
    Some(Some(if neg { -v } else { v }))
}

fn local_blank(t: &[char]) -> Text {
    let mut out = t.to_vec();
    for m in re(r"/\*.*?\*/|//[^\n]*", DOTALL).find_all(t) {
        for i in m[0].unwrap()..m[1].unwrap() { out[i] = ' '; }
    }
    out
}

/// `_close`: the index just past the brace that closes the one at `at`, or -1.
fn close_brace(text: &[char], at: usize) -> isize {
    let mut depth = 0;
    for (i, &c) in text[at..].iter().enumerate() {
        if c == '{' { depth += 1; } else if c == '}' { depth -= 1; } else { continue; }
        if depth == 0 { return (at + i + 1) as isize; }
    }
    -1
}

fn split_ws(t: &[char]) -> Vec<&[char]> {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect()
}

fn normal(ctype: &[char]) -> Text {
    let words: Vec<Text> = split_ws(ctype).into_iter().filter(|w| !["const", "volatile", "register"].iter().any(|k| cs(k).as_slice() == *w)).map(|w| w.to_vec()).collect();
    let mut out = vec![];
    for (i, w) in words.iter().enumerate() { if i > 0 { out.push(' '); } out.extend_from_slice(w); }
    out
}

#[derive(Clone)]
struct Member { uid: usize, name: Text, ctype: Text, stars: usize, dims: Vec<Text>, offset: i128, size: i128, align: i128 }

impl Member {
    fn declaration(&self) -> Text {
        let mut s = cat(&[&self.ctype, &cs(" "), &vec!['*'; self.stars], &self.name]);
        for d in &self.dims { s.push('['); s.extend_from_slice(d); s.push(']'); }
        s.push(';');
        s
    }
}

struct Struct { tag: Option<Text>, alias: Option<Text>, members: Vec<Member>, size: i128, align: i128, start: usize, end: usize, in_source: bool }

#[derive(Clone)]
struct Raw { body: Text, tag: Option<Text>, alias: Option<Text>, start: usize, end: usize, in_source: bool }

struct Types { raw: HashMap<Text, Raw>, aliases: HashMap<Text, Text>, cache: HashMap<Text, Option<usize>>, arena: Vec<Struct>, uids: usize }

fn gopt<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) { (Some(a), Some(b)) => Some(&t[a..b]), _ => None }
}

fn fullmatch(p: &str, t: &[char], flags: u32) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z"), flags).match_at(t, 0)
}

impl Types {
    fn new(source: &[char], header: &[char]) -> Types {
        let mut ty = Types { raw: HashMap::new(), aliases: HashMap::new(), cache: HashMap::new(), arena: vec![], uids: 0 };
        let alias_rx = re(r"\btypedef\s+((?:struct\s+)?[A-Za-z_][\w ]*?)\s+([A-Za-z_]\w*)\s*;", 0);
        let struct_rx = re(r"(\btypedef\s+)?\bstruct\s+([A-Za-z_]\w*)?\s*\{", 0);
        let tail_rx = re(r"\s*([A-Za-z_]\w*)?\s*;", 0);
        for (text, in_source) in [(header, false), (source, true)] {
            let clean = local_blank(text);
            for m in alias_rx.find_all(&clean) {
                let (t, n) = (g(&clean, &m, 1), g(&clean, &m, 2));
                let words = split_ws(t);
                if !strip(t).starts_with(&cs("struct")) || *words.last().unwrap() != n {
                    ty.aliases.insert(n.to_vec(), normal(t));
                }
            }
            for m in struct_rx.find_all(&clean) {
                let end = close_brace(&clean, m[1].unwrap() - 1);
                if end < 0 { continue; }
                let end = end as usize;
                let tail = tail_rx.match_at(from(&clean, end), 0);
                let tag = gopt(&clean, &m, 2).map(|t| t.to_vec());
                let alias = match (&tail, gopt(&clean, &m, 1)) {
                    (Some(t), Some(_)) => gopt(from(&clean, end), t, 1).map(|a| a.to_vec()),
                    _ => None,
                };
                let stop = match &tail { Some(t) => end + t[1].unwrap(), None => end };
                let key = tag.clone().or_else(|| alias.clone());
                if let Some(key) = key {
                    ty.raw.insert(key, Raw { body: sl(&clean, m[1].unwrap(), end - 1).to_vec(), tag: tag.clone(), alias: alias.clone(), start: m[0].unwrap(), end: stop, in_source });
                    if let (Some(a), Some(t)) = (&alias, &tag) {
                        ty.aliases.insert(a.clone(), cat(&[&cs("struct "), t]));
                    }
                }
            }
        }
        ty
    }

    fn resolve(&self, ctype: &[char]) -> Text {
        let mut ctype = normal(ctype);
        let mut depth = 0;
        while let Some(a) = self.aliases.get(&ctype) {
            if depth >= 8 { break; }
            ctype = a.clone();
            depth += 1;
        }
        ctype
    }

    /// `struct(name, depth)`: `Some(None)` is Python's None.
    fn structure(&mut self, name: &[char], depth: usize) -> R<Option<usize>> {
        if depth > 6 { return Some(None); }
        let name = self.resolve(name);
        let key = if name.starts_with(&cs("struct ")) { strip(&name[7..]).to_vec() } else { name };
        if let Some(v) = self.cache.get(&key) { return Some(*v); }
        let Some(raw) = self.raw.get(&key).cloned() else { return Some(None) };
        self.cache.insert(key.clone(), None);
        let (mut members, mut offset, mut align): (Vec<Member>, i128, i128) = (vec![], 0, 1);
        let fp = re(r"(?:(.+?)\(\s*\*\s*([A-Za-z_]\w*)\s*\)\s*\(.*\))\Z", DOTALL);
        let decl_pat = r"((?:struct\s+)?[A-Za-z_][\w ]*?)\s*((?:\*\s*)*[A-Za-z_]\w*(?:\s*\[[^\]]*\])*(?:\s*,\s*(?:\*\s*)*[A-Za-z_]\w*(?:\s*\[[^\]]*\])*)*)";
        let dim_rx = re(r"\[([^\]]*)\]", 0);
        for part in raw.body.split(|&c| c == ';') {
            let part = strip(part);
            if part.is_empty() { continue; }
            if part.contains(&'{') || part.contains(&':') || split_ws(part).iter().any(|w| *w == cs("union").as_slice()) { return Some(None); }
            if fp.match_at(part, 0).is_some() { return Some(None); }
            let Some(m) = fullmatch(decl_pat, part, DOTALL) else { return Some(None) };
            let base = normal(g(part, &m, 1));
            for declarator in g(part, &m, 2).split(|&c| c == ',') {
                let Some(d) = fullmatch(r"\s*((?:\*\s*)*)([A-Za-z_]\w*)((?:\s*\[[^\]]*\])*)\s*", declarator, 0) else { return Some(None) };
                let stars = g(declarator, &d, 1).iter().filter(|&&c| c == '*').count();
                let dims: Vec<Text> = dim_rx.find_all(g(declarator, &d, 3)).iter().map(|x| g(g(declarator, &d, 3), x, 1).to_vec()).collect();
                let mut count: i128 = 1;
                for dim in &dims {
                    match py_int0(strip(dim))? {
                        Some(v) => count = count.checked_mul(v)?,
                        None => return Some(None),
                    }
                }
                let (size, alignment);
                if stars > 0 {
                    size = 4; alignment = 4;
                } else {
                    let resolved = self.resolve(&base);
                    if let Some(s) = scalar(&resolved) {
                        size = s; alignment = s;
                    } else {
                        let Some(id) = self.structure(&resolved, depth + 1)? else { return Some(None) };
                        size = self.arena[id].size; alignment = self.arena[id].align;
                    }
                }
                offset = (offset + alignment - 1).div_euclid(alignment) * alignment;
                self.uids += 1;
                members.push(Member { uid: self.uids, name: g(declarator, &d, 2).to_vec(), ctype: base.clone(), stars, dims, offset, size: size.checked_mul(count)?, align: alignment });
                offset += size * count;
                align = align.max(alignment);
            }
        }
        let size = (offset + align - 1).div_euclid(align) * align;
        self.arena.push(Struct { tag: raw.tag, alias: raw.alias, members, size, align, start: raw.start, end: raw.end, in_source: raw.in_source });
        let id = self.arena.len() - 1;
        self.cache.insert(key, Some(id));
        Some(Some(id))
    }
}

/// `pairs(compiled, target, relocated, big)`: `{old offset: new offset}` as ordered pairs.
pub fn pairs(compiled: &[u8], target: &[u8], relocated: &[i128], big: bool) -> Vec<(i128, i128)> {
    if compiled.is_empty() || compiled.len() != target.len() || compiled.len() % 4 != 0 { return vec![]; }
    let word = |b: &[u8]| -> u32 { let a = [b[0], b[1], b[2], b[3]]; if big { u32::from_be_bytes(a) } else { u32::from_le_bytes(a) } };
    let mut out: Vec<(i128, i128)> = vec![];
    for at in (0..compiled.len()).step_by(4) {
        if relocated.contains(&(at as i128)) { continue; }
        let (x, y) = (word(&compiled[at..at + 4]), word(&target[at..at + 4]));
        if x == y || x >> 16 != y >> 16 || !LOAD_STORE.contains(&(x >> 26)) || [28, 29, 30].contains(&((x >> 21) & 31)) { continue; }
        let (mut old, mut new) = ((x & 0xffff) as i128, (y & 0xffff) as i128);
        if old >= 0x8000 { old -= 0x10000; }
        if new >= 0x8000 { new -= 0x10000; }
        match out.iter().find(|(k, _)| *k == old) {
            Some((_, v)) => if *v != new { return vec![]; },
            None => out.push((old, new)),
        }
    }
    out
}

#[derive(Clone)]
struct Access { start: usize, end: usize, group: (usize, usize), struct_id: usize, member: Member, offset: i128 }

impl Access { fn key(&self) -> (usize, i128) { (self.struct_id, self.offset) } }

struct Chain { m: Vec<Option<usize>>, accesses: Vec<Access> }

fn declarations(source: &[char], types: &mut Types) -> R<Vec<(Text, (usize, bool, bool))>> {
    let mut out: Vec<(Text, (usize, bool, bool))> = vec![];
    let declared = re(r"((?:struct\s+)?[A-Za-z_]\w*)\s+((?:\*\s*)?)([A-Za-z_]\w*)\s*((?:\[[^\]]*\])?)\s*(?=[,;)=\[])", 0);
    let clean = local_blank(source);
    for m in declared.find_all(&clean) {
        let stars = g(&clean, &m, 2);
        let found = types.structure(g(&clean, &m, 1), 0)?;
        if let Some(id) = found {
            if stars.iter().filter(|&&c| c == '*').count() <= 1 {
                let name = g(&clean, &m, 3).to_vec();
                if !out.iter().any(|(n, _)| *n == name) {
                    out.push((name, (id, !strip(stars).is_empty(), !g(&clean, &m, 4).is_empty())));
                }
            }
        }
    }
    Some(out)
}

fn chains(source: &[char], types: &mut Types) -> R<Vec<Chain>> {
    let clean = local_blank(source);
    let declared = declarations(source, types)?;
    let chain_rx = re(r"(?<![\w.>&])([A-Za-z_]\w*)(\s*\[[^\[\]]*\])?((?:\s*(?:->|\.)\s*[A-Za-z_]\w*)+)", 0);
    let step_rx = re(r"\s*(->|\.)\s*([A-Za-z_]\w*)", 0);
    let mut out = vec![];
    for m in chain_rx.find_all(&clean) {
        let Some((_, decl)) = declared.iter().find(|(n, _)| n == g(&clean, &m, 1)) else { continue };
        let (current, pointer, array) = *decl;
        let steps_text = g(&clean, &m, 3);
        let m3 = m[6].unwrap();
        let steps = step_rx.find_all(steps_text);
        let op = |s: &Vec<Option<usize>>| g(steps_text, s, 1).to_vec();
        let name = |s: &Vec<Option<usize>>| g(steps_text, s, 2).to_vec();
        let first = op(&steps[0]);
        let indexed = gopt(&clean, &m, 2).is_some_and(|x| !x.is_empty());
        let arrow = first == cs("->");
        if arrow != (pointer && !indexed) || (!arrow && pointer && !indexed) { continue; }
        if !arrow && !indexed && array { continue; }
        let mut groups: Vec<(usize, Member, i128, usize, usize)> = vec![];
        let (mut offset, mut member, mut struct_id, mut ok): (i128, Option<Member>, usize, bool) = (0, None, current, true);
        let mut base = m3;
        for (index, step) in steps.iter().enumerate() {
            let stop_op = op(step);
            if index > 0 && stop_op == cs("->") {
                let Some(mem) = &member else { ok = false; break };
                if mem.stars != 1 || !mem.dims.is_empty() { ok = false; break; }
                groups.push((struct_id, mem.clone(), offset, base, m3 + step[0].unwrap()));
                let Some(next) = types.structure(&mem.ctype.clone(), 0)? else { ok = false; break };
                struct_id = next;
                offset = 0;
                base = m3 + step[0].unwrap();
            } else if index > 0 {
                let Some(mem) = &member else { ok = false; break };
                if mem.stars != 0 || !mem.dims.is_empty() { ok = false; break; }
                let Some(inner) = types.structure(&mem.ctype.clone(), 0)? else { ok = false; break };
                let found = types.arena[inner].members.iter().find(|x| x.name == name(step)).cloned();
                let Some(f) = found else { ok = false; break };
                offset += f.offset;
                member = Some(f);
                continue;
            }
            let found = types.arena[struct_id].members.iter().find(|x| x.name == name(step)).cloned();
            let Some(f) = found else { ok = false; break };
            offset = if stop_op == cs("->") || index == 0 { f.offset } else { offset + f.offset };
            member = Some(f);
        }
        let Some(last) = member else { continue };
        if !ok { continue; }
        groups.push((struct_id, last, offset, base, m[7].unwrap()));
        let accesses = groups.into_iter().map(|(s, mem, at, a, b)| Access { start: m[0].unwrap(), end: m[1].unwrap(), group: (a, b), struct_id: s, member: mem, offset: at }).collect();
        out.push(Chain { m, accesses });
    }
    Some(out)
}

fn relayout(types: &Types, id: usize, moved: &HashMap<usize, i128>) -> Option<Text> {
    let found = &types.arena[id];
    let (mut lines, mut at, mut index): (Vec<Text>, i128, usize) = (vec![], 0, 0);
    for member in &found.members {
        at = (at + member.align - 1).div_euclid(member.align) * member.align;
        let offset = *moved.get(&member.uid).unwrap_or(&at);
        if offset < at || offset.rem_euclid(member.align) != 0 { return None; }
        if offset > at {
            lines.push(cs(&format!("char _pad{:X}[0x{}];", index, hexs(offset - at))));
            index += 1;
        }
        lines.push(member.declaration());
        at = offset + member.size;
    }
    let mut body: Text = vec![];
    for (i, l) in lines.iter().enumerate() { if i > 0 { body.extend(cs("\n    ")); } body.extend_from_slice(l); }
    let mut head = cs(if found.alias.is_some() { "typedef struct" } else { "struct" });
    if let Some(t) = &found.tag { head.push(' '); head.extend_from_slice(t); }
    let mut out = cat(&[&head, &cs(" {\n    "), &body, &cs("\n}")]);
    if let Some(a) = &found.alias { out.push(' '); out.extend_from_slice(a); }
    out.push(';');
    Some(out)
}

fn spelled(m: &Member) -> Text {
    strip(&cat(&[&m.ctype, &cs(" "), &vec!['*'; m.stars]])).to_vec()
}

/// `from_pairs(source, header, offsets)`; `None` leaves the case to Python.
pub fn from_pairs(source: &[char], header: &[char], offsets: &[(i128, i128)]) -> R<Vec<Text>> {
    if offsets.is_empty() || source.is_empty() { return Some(vec![]); }
    let mut types = Types::new(source, header);
    let chain_list = chains(source, &mut types)?;
    let mut by_offset: Vec<(i128, Vec<(usize, i128)>)> = vec![];
    for c in &chain_list {
        for a in &c.accesses {
            if offsets.iter().any(|(k, _)| *k == a.offset) {
                let i = match by_offset.iter().position(|(k, _)| *k == a.offset) { Some(i) => i, None => { by_offset.push((a.offset, vec![])); by_offset.len() - 1 } };
                if !by_offset[i].1.contains(&a.key()) { by_offset[i].1.push(a.key()); }
            }
        }
    }
    let mut moved: Vec<((usize, i128), i128)> = vec![];
    for (old, keys) in &by_offset {
        if keys.len() == 1 { moved.push((keys[0], offsets.iter().find(|(k, _)| k == old).unwrap().1)); }
    }
    if moved.is_empty() { return Some(vec![]); }
    let moved_to = |k: (usize, i128)| moved.iter().find(|(m, _)| *m == k).map(|(_, v)| *v);
    let mut out: Vec<Text> = vec![];
    // the struct laid out again: only for a moved field read directly (not inside a nested struct value)
    let mut direct: Option<Vec<(usize, (i128, usize))>> = Some(vec![]);
    'outer: for c in &chain_list {
        for a in &c.accesses {
            if let Some(new) = moved_to(a.key()) {
                if a.member.offset != a.offset || !types.arena[a.struct_id].in_source { direct = None; break; }
                let d = direct.as_mut().unwrap();
                match d.iter().position(|(k, _)| *k == a.member.uid) { Some(i) => d[i].1 = (new, a.struct_id), None => d.push((a.member.uid, (new, a.struct_id))) }
            }
        }
        if direct.is_none() { break 'outer; }
    }
    if let Some(direct) = direct.filter(|d| !d.is_empty()) {
        let mut structs: Vec<usize> = vec![];
        for (_, (_, s)) in &direct { if !structs.contains(s) { structs.push(*s); } }
        let mut edits: Vec<((usize, usize), Text)> = vec![];
        let mut ok = true;
        for st in structs {
            let moved_members: HashMap<usize, i128> = direct.iter().filter(|(_, (_, s))| *s == st).map(|(k, (at, _))| (*k, *at)).collect();
            match relayout(&types, st, &moved_members) {
                Some(text) => { let key = (types.arena[st].start, types.arena[st].end); edits.retain(|(k, _)| *k != key); edits.push((key, text)); }
                None => { ok = false; break; }
            }
        }
        if ok {
            edits.sort_by(|a, b| a.0.cmp(&b.0));
            let mut relaid = source.to_vec();
            for ((start, end), text) in edits.into_iter().rev() { relaid = cat(&[sl(&relaid, 0, start), &text, from(&relaid, end)]); }
            out.push(relaid);
        }
    }
    // every use written at its new offset, whatever header defines the struct
    let mut rewritten = source.to_vec();
    let mut order: Vec<&Chain> = chain_list.iter().collect();
    order.sort_by_key(|c| std::cmp::Reverse(c.m[0].unwrap()));
    for c in order {
        if !c.accesses.iter().any(|a| moved_to(a.key()).is_some()) { continue; }
        let mut expr = sl(source, c.m[0].unwrap(), c.m[6].unwrap()).to_vec();
        for (index, a) in c.accesses.iter().enumerate() {
            let (start, stop) = a.group;
            let rewrite = match moved_to(a.key()) {
                Some(new) if a.member.dims.is_empty() && !(a.member.stars == 0 && types.structure(&a.member.ctype.clone(), 0)?.is_some()) => Some(new),
                _ => None,
            };
            if let Some(new) = rewrite {
                let via_value = index == 0 && lstrip(sl(source, start, stop)).first() == Some(&'.');
                let base = if via_value { cat(&[&cs("&"), &expr]) } else { expr.clone() };
                let plain = fullmatch(IDENT_ONLY, &base, 0).is_some();
                let shown = if plain { base } else { cat(&[&cs("("), &base, &cs(")")]) };
                expr = cat(&[&cs("(*("), &spelled(&a.member), &cs(" *)((char *)"), &shown, &cs(&format!(" + 0x{}))", hexs(new)))]);
            } else {
                expr.extend_from_slice(sl(source, start, stop));
            }
        }
        rewritten = cat(&[sl(&rewritten, 0, c.m[0].unwrap()), &expr, from(&rewritten, c.m[1].unwrap())]);
    }
    if rewritten != source { out.push(rewritten); }
    let mut uniq: Vec<Text> = vec![];
    for t in out { if t != source && !uniq.contains(&t) { uniq.push(t); } }
    Some(uniq)
}

const IDENT_ONLY: &str = r"[A-Za-z_]\w*";

pub fn variants(source: &[char], _name: &[char], header: &[char], asm: &[char]) -> R<Vec<(Text, Text)>> {
    let mut types = Types::new(source, header);
    let chain_list = chains(source, &mut types)?;
    let accesses: Vec<&Access> = chain_list.iter().flat_map(|c| c.accesses.iter()).collect();
    let mut kinds: Vec<usize> = vec![];
    for a in &accesses { if !kinds.contains(&a.struct_id) { kinds.push(a.struct_id); } }
    if kinds.len() != 1 { return Some(vec![]); }
    let mut mine: Vec<i128> = accesses.iter().map(|a| a.offset).collect();
    mine.sort();
    mine.dedup();
    let access_rx = re(r"^(?:l[bhwd]u?|s[bhwd]|l[wd]c1|s[wd]c1)\s+\$\w+,\s*(-?(?:0x[0-9A-Fa-f]+|\d+))\(\$(\w+)\)\s*$", 0);
    let mut theirs: Vec<i128> = vec![];
    for line in splitlines(asm) {
        let line = match find_sub(line, &cs("*/")) { Some(i) => &line[i + 2..], None => line };
        // `line.split('*/', 1)[-1]` keeps what follows the first `*/`
        let line = strip(line);
        if let Some(m) = access_rx.match_at(line, 0) {
            let reg = g(line, &m, 2);
            if !["sp", "gp", "fp", "29", "28", "30"].iter().any(|r| cs(r).as_slice() == reg) {
                let v = py_int0(g(line, &m, 1))?;
                match v { Some(v) => if !theirs.contains(&v) { theirs.push(v); }, None => return None }
            }
        }
    }
    theirs.sort();
    if mine.len() != theirs.len() || mine == theirs || mine.is_empty() { return Some(vec![]); }
    let pairs: Vec<(i128, i128)> = mine.into_iter().zip(theirs).collect();
    Some(from_pairs(source, header, &pairs)?.into_iter().map(|t| (cs("field_offsets"), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let ints = |s: &str| -> Vec<i128> { if s == "[]" { vec![] } else { items(s).iter().map(|x| x.parse().unwrap()).collect() } };
    match name {
        "field_offsets.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))),
        "field_offsets.from_pairs" => {
            let offsets: Vec<(i128, i128)> = items(a[2]).iter().map(|kv| { let p = items(kv); (p[0].parse().unwrap(), p[1].parse().unwrap()) }).collect();
            Some(from_pairs(&text(a[0]), &text(a[1]), &offsets).map_or("ni".into(), |v| list(&v, |t| s(t))))
        }
        "field_offsets.pairs" => {
            let bytes = |s: &str| -> Vec<u8> { ints(s).into_iter().map(|v| v as u8).collect() };
            let r = pairs(&bytes(a[0]), &bytes(a[1]), &ints(a[2]), boolean(a[3]));
            Some(list(&r, |(k, v)| format!("[{k},{v}]")))
        }
        _ => None,
    }
}

/// `Types(source, header)` for modules that only read a struct's members (statement_slide): `members(name)` is
/// `Types.struct(name)` as `(member name, has array dimensions, byte size, byte offset)`; `Some(None)` is Python's
/// `None` (no such or unsizable struct), `None` is "leave to Python" (a dimension this twin does not decide).
pub struct Layouts(Types);

impl Layouts {
    pub fn new(source: &[char], header: &[char]) -> Layouts {
        Layouts(Types::new(source, header))
    }
    pub fn members(&mut self, name: &[char]) -> Option<Option<Vec<(Text, bool, i128, i128)>>> {
        let id = self.0.structure(name, 0)?;
        Some(id.map(|i| self.0.arena[i].members.iter().map(|m| (m.name.clone(), !m.dims.is_empty(), m.size, m.offset)).collect()))
    }
}

/// One member of a struct as `typed_run_slide` reads it: name, array dimensions present, byte size, byte offset.
pub struct PointerMember { pub name: Text, pub has_dims: bool, pub size: i128, pub offset: i128 }

/// One member of a struct as `stored_constant_operand` reads it.
pub struct MemberInfo { pub name: Text, pub ctype: Text, pub stars: usize, pub has_dims: bool, pub size: i128 }

impl Layouts {
    /// `{var: record for var, (record, pointer, array) in _declarations(source, types).items() if pointer and not array}` in
    /// first-seen order, the records as their members; `None` is "leave to Python".
    pub fn pointer_records(&mut self, source: &[char]) -> Option<Vec<(Text, Vec<PointerMember>)>> {
        let found = declarations(source, &mut self.0)?;
        let mut out = vec![];
        for (name, (id, pointer, array)) in found {
            if !pointer || array { continue; }
            let members = self.0.arena[id].members.iter().map(|m| PointerMember { name: m.name.clone(), has_dims: !m.dims.is_empty(), size: m.size, offset: m.offset }).collect();
            out.push((name, members));
        }
        Some(out)
    }
    /// `Types.resolve(ctype)`.
    pub fn resolve(&self, ctype: &[char]) -> Text { self.0.resolve(ctype) }
    /// `{var: record for var, (record, _, array) in _declarations(source, types).items() if not array}` in first-seen order;
    /// `None` is "leave to Python".
    pub fn pointers(&mut self, source: &[char]) -> Option<Vec<(Text, Vec<MemberInfo>)>> {
        let found = declarations(source, &mut self.0)?;
        let mut out = vec![];
        for (name, (id, _, array)) in found {
            if array { continue; }
            let members = self.0.arena[id].members.iter().map(|m| MemberInfo { name: m.name.clone(), ctype: m.ctype.clone(), stars: m.stars, has_dims: !m.dims.is_empty(), size: m.size }).collect();
            out.push((name, members));
        }
        Some(out)
    }
}
