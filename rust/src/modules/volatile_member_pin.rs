//! volatile_member_pin.py: struct members made `volatile`, so a run of accesses through one record pointer keeps its source order.
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;

const FAMILY: &str = "volatile_member_pin";
const LIMIT: usize = 24;
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

type Name = Vec<char>;
/// (offset or None, start of the declaration, its end, start of the member's name, is pointer)
type Info = (Option<i128>, usize, usize, usize, bool);
/// An insertion-ordered mapping with Python's dict update rule: a repeated key keeps its first position.
struct Dict<V>(Vec<(Name, V)>);
impl<V> Dict<V> {
    fn set(&mut self, k: Name, v: V) {
        match self.0.iter_mut().find(|e| e.0 == k) { Some(e) => e.1 = v, None => self.0.push((k, v)) }
    }
    fn get(&self, k: &[char]) -> Option<&V> { self.0.iter().find(|e| e.0 == k).map(|e| &e.1) }
}

fn size_of(t: &str) -> Option<i128> {
    Some(match t {
        "u8" | "s8" | "char" | "unsigned char" | "signed char" => 1,
        "u16" | "s16" | "short" | "unsigned short" => 2,
        "s32" | "u32" | "int" | "unsigned int" | "long" | "f32" | "float" => 4,
        "s64" | "u64" | "f64" | "double" => 8,
        _ => return None,
    })
}

fn words(t: &[char]) -> String {
    let mut out: Vec<String> = vec![];
    let mut cur = String::new();
    for &c in t {
        if crate::scan::py_isspace(c) { if !cur.is_empty() { out.push(std::mem::take(&mut cur)); } } else { cur.push(c); }
    }
    if !cur.is_empty() { out.push(cur); }
    out.join(" ")
}

/// `_records`. `Err`: Python raises (`int('010', 0)` on an array count).
fn records(clean: &[char]) -> Result<Dict<Dict<Info>>, ()> {
    let record = rx(&[&cs(&format!(r"typedef\s+struct(?:\s+{ID})?\s*\{{(?P<body>[^{{}}]*)\}}\s*(?P<name>{ID})\s*;"))], 0);
    let member = rx(&[&cs(&format!(r"(?P<type>[A-Za-z_][\w\s]*?)(?P<stars>[\s*]*)\b(?P<name>{ID})\s*(?:\[\s*(?P<count>{NUM})\s*\])?\s*;"))], 0);
    let mut records = Dict(vec![]);
    for rec in record.find_all(clean) {
        let (bs, be) = span(&rec, 1);
        let (mut members, mut at): (Dict<Info>, Option<i128>) = (Dict(vec![]), Some(0));
        for part in finditer(&member, clean, bs, be) {
            let pointer = grp(clean, &part, 2).unwrap().contains(&'*');
            let size = if pointer { Some(4) } else { size_of(&words(grp(clean, &part, 1).unwrap())) };
            match size {
                None => at = None,
                Some(sz) => if let Some(a) = at { at = Some((a + sz - 1) / sz * sz); },
            }
            members.set(grp(clean, &part, 3).unwrap().to_vec(), (at, part[2].unwrap(), part[1].unwrap(), part[6].unwrap(), pointer));
            if let (Some(a), Some(sz)) = (at, size) {
                let count = match grp(clean, &part, 4) { Some(c) => int0(c)?.ok_or(())? as i128, None => 1 };
                at = Some(a + sz * count);
            }
        }
        records.set(grp(clean, &rec, 2).unwrap().to_vec(), members);
    }
    Ok(records)
}

/// `_runs`: lists of (start, end) of adjacent simple statements.
fn runs(clean: &[char], opening: usize, closing: usize) -> Vec<Vec<(usize, usize)>> {
    let skip = rx(&[&cs(r"\s*(?:if|else|while|for|do|switch|case|default|return|goto|break|continue|typedef)\b")], 0);
    let (mut runs, mut run, mut start, mut depth) = (vec![], vec![], opening + 1, 0i64);
    for at in opening + 1..closing {
        match clean[at] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ch @ ('{' | '}' | ':' | ';') if depth == 0 => {
                let seg = &clean[start..at];
                if ch == ';' && !strip(seg).is_empty() && skip.match_at(seg, 0).is_none() {
                    run.push((start, at + 1));
                } else {
                    runs.push(std::mem::take(&mut run));
                }
                start = at + 1;
            }
            _ => {}
        }
    }
    runs.push(run);
    runs.into_iter().filter(|r| r.len() > 1).collect()
}

type Group = Vec<(Name, bool, Option<(usize, usize, Vec<char>)>)>;

fn volatile(m: &Info) -> (usize, usize, Vec<char>) {
    let at = if m.4 { m.3 } else { m.1 };
    (at, at, cs("volatile "))
}

/// `_children`: (key, position, source) for each choice of one loaded member and the one or two members stored before it.
fn children(source: &[char], members: &Dict<Info>, group: &Group, found: &mut Vec<((i64, i64, Vec<usize>), usize, Vec<char>)>) {
    let raws: Vec<(usize, usize, Vec<char>)> = group.iter().filter_map(|g| g.2.clone()).collect();
    for (at, (loaded, loads, _)) in group.iter().enumerate() {
        if !loads { continue; }
        let mut stored: Vec<&Name> = vec![];
        for (m, load, _) in &group[..at] {
            if !load && m != loaded && !stored.contains(&m) { stored.push(m); }
        }
        let n = stored.len();
        let mut choices: Vec<(i64, Vec<usize>)> = vec![];
        for i in 0..n { for j in i + 1..n { choices.push((0, vec![i, j])); } }
        for i in 0..n { choices.push((1, vec![i])); }
        choices.sort_by_key(|c| (1.max(*c.1.iter().max().unwrap() as i64), c.0, c.1.clone()));
        for (kind, picked) in choices.into_iter().take(LIMIT) {
            let mut pins: Vec<&Name> = picked.iter().map(|&i| stored[i]).collect();
            pins.push(loaded);
            let vol = cs("volatile");
            if pins.iter().any(|m| {
                let inf = members.get(m).unwrap();
                find_sub(&source[inf.1..inf.2], &vol, 0).is_some()
            }) { continue; }
            let mut edits = raws.clone();
            edits.extend(pins.iter().map(|m| volatile(members.get(m).unwrap())));
            edits.sort();
            let mut text = source.to_vec();
            for (b, e, new) in edits.iter().rev() { text = join(&[&text[..*b], new, &text[*e..]]); }
            let rank = 1.max(*picked.iter().max().unwrap() as i64);
            found.push(((rank, kind, picked), at, text));
        }
    }
}

/// `variants(source, name)`. `None`: Python raises (`int('010', 0)` on an array count or a raw offset).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = find_ch(&clean, '{', sp.0, sp.1);
    let closing = rfind_ch(&clean, '}', 0, sp.1);
    let pre = rx(&[&cs(r"^\s*#")], MULTILINE);
    let (Some(opening), Some(closing)) = (opening, closing) else { return Some(vec![]) };
    if closing < opening || pre.search(&clean[sp.0..sp.1], 0).is_some() { return Some(vec![]); }
    let recs = records(&clean).ok()?;
    if recs.0.is_empty() { return Some(vec![]); }
    let alts: Vec<Vec<char>> = recs.0.iter().map(|r| escape(&r.0)).collect();
    let alt = alts.join(&'|');
    let ptr = rx(&[&cs(r"\b(?P<type>"), &alt, &cs(&format!(r")\s*\*\s*(?P<var>{ID})\b"))], 0);
    let seg = &clean[sp.0..sp.1];
    let mut pointers: Dict<Name> = Dict(vec![]);
    for m in ptr.find_all(seg) {
        pointers.set(grp(seg, &m, 2).unwrap().to_vec(), grp(seg, &m, 1).unwrap().to_vec());
    }
    let runs = runs(&clean, opening, closing);
    let raw = rx(&[&cs(&format!(r"\*\(\s*{ID}[\s*]*\*\s*\)\s*\(\s*\(\s*(?:char|u8|s8)\s*\*\s*\)\s*(?P<base>{ID})\s*\+\s*(?P<off>{NUM})\s*\)"))], 0);
    let store_re = rx(&[&cs(r"\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")], 0);
    let eq_re = rx(&[&cs(r"\s*=(?!=)")], 0);
    let mut found = vec![];
    for (var, kind) in &pointers.0 {
        let members = recs.get(kind).unwrap();
        let mut by_offset: Vec<(i128, Name)> = vec![];
        for (m, info) in &members.0 {
            if let Some(o) = info.0 {
                match by_offset.iter_mut().find(|e| e.0 == o) { Some(e) => e.1 = m.clone(), None => by_offset.push((o, m.clone())) }
            }
        }
        let access = rx(&[&cs(r"(?<![\w.>])(?<!->)"), &escape(var), &cs(&format!(r"\s*->\s*(?P<member>{ID})(?!\s*(?:->|\.|\[))"))], 0);
        for statements in &runs {
            let mut group: Group = vec![];
            let mut all = statements.clone();
            all.push((closing, closing));
            for (begin, end) in all {
                let text = &clean[begin..end];
                let plain: Vec<Caps> = access.find_all(text).into_iter().filter(|m| members.get(grp(text, m, 1).unwrap()).is_some()).collect();
                let mut raws: Vec<(Caps, Name)> = vec![];
                for m in raw.find_all(text) {
                    if grp(text, &m, 1).unwrap() != &var[..] { continue; }
                    let off = int0(grp(text, &m, 2).unwrap()).ok()?.map(|v| v as i128);
                    if let Some(o) = off {
                        if let Some(e) = by_offset.iter().find(|e| e.0 == o) { raws.push((m, e.1.clone())); }
                    }
                }
                if plain.len() + raws.len() != 1 {
                    if group.len() > 1 { children(source, members, &group, &mut found); }
                    group = vec![];
                    continue;
                }
                let (hs, he, member) = if let Some(m) = plain.first() {
                    (m[0].unwrap(), m[1].unwrap(), grp(text, m, 1).unwrap().to_vec())
                } else {
                    (raws[0].0[0].unwrap(), raws[0].0[1].unwrap(), raws[0].1.clone())
                };
                let after = &text[he..];
                let stored = strip(&text[..hs]).is_empty() && store_re.match_at(after, 0).is_some();
                let loads = !stored || eq_re.match_at(after, 0).is_none();
                let rewrite = if plain.is_empty() { Some((begin + hs, begin + he, join(&[var, &cs("->"), &member]))) } else { None };
                group.push((member, loads, rewrite));
            }
        }
    }
    found.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut seen: Vec<&Vec<char>> = vec![];
    for (_, _, text) in &found {
        if !seen.contains(&text) { seen.push(text); out.push((cs(FAMILY), text.clone())); }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_member_pin.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
