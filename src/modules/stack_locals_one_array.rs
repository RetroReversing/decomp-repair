//! stack_locals_one_array.py: separate stack locals that one call receives as a single block, declared as one word array.
//! Complete; `ni` where the Python's integers would not fit (an offset or index beyond 128 bits).
use super::csource::{blank, find};
use super::pattern_repairs::{close, group, re, re_m, rstrip, slice, Edit};
use super::cs;
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "stack_locals_one_array";
const GAP: u128 = 0x20;
const WORDS: [&str; 7] = ["s32", "u32", "M2C_UNK", "M2C_UNK32", "int", "unsigned", "long"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

struct Member {
    off: u128,
    typ: String,
    pointer: bool,
    count: Option<usize>,
    m: Caps,
    off_text: String,
    indent: Text,
    star: Text,
}

impl Member {
    fn array(&self) -> bool {
        self.count.is_some_and(|c| c != 0)
    }
    fn elements(&self) -> usize {
        match self.count {
            Some(c) if c != 0 => c,
            _ => 1,
        }
    }
}

fn decl_re() -> crate::pyre::Regex {
    re_m(
        r"^([ \t]*)([A-Za-z_]\w*(?:[ \t]+[A-Za-z_]\w*)*?)([ \t]*\*+[ \t]*|[ \t]+)sp([0-9A-Fa-f]+)(?:\[(\d+)\])?[ \t]*;[ \t]*\n",
    )
}

fn parse(t: &[char], radix: u32) -> R<u128> {
    u128::from_str_radix(&st(t), radix).map_err(|_| ())
}

/// `_members(body)`.
fn members(body: &[char]) -> R<Vec<Member>> {
    let mut found = vec![];
    for m in decl_re().find_all(body) {
        let words: Vec<String> = st(group(body, &m, 2)).split_whitespace().map(|s| s.to_string()).collect();
        let typ = words.join(" ");
        let pointer = group(body, &m, 3).contains(&'*');
        if ["return", "else", "goto", "typedef"].contains(&words[0].as_str()) || !(pointer || WORDS.contains(&typ.as_str())) {
            continue;
        }
        let count = if m[10].is_some() { Some(parse(group(body, &m, 5), 10)? as usize) } else { None };
        found.push(Member {
            off: parse(group(body, &m, 4), 16)?,
            typ,
            pointer,
            count,
            off_text: st(group(body, &m, 4)),
            indent: group(body, &m, 1).to_vec(),
            star: group(body, &m, 3).to_vec(),
            m,
        });
    }
    found.sort_by_key(|x| x.off);
    Ok(found)
}

/// `_block(members, bare, gap)`: indexes into `members` of the block.
fn block(members: &[Member], bare: &[char], gap: u128) -> Vec<usize> {
    let mut by_off: BTreeMap<u128, usize> = BTreeMap::new();
    for (i, item) in members.iter().enumerate() {
        by_off.entry(item.off).or_insert(i);
    }
    for item in members {
        let name = format!("sp{}", item.off_text);
        let escaped = re(&format!(r"(?&)\s*{name}\b")).search(bare, 0).is_some();
        if !(escaped || (item.array() && re(&format!(r"(?<![\w.>]){name}\b(?!\s*\[)")).search(bare, 0).is_some())) {
            continue;
        }
        if item.pointer && !item.array() && escaped {
            return vec![];
        }
        let mut out = vec![];
        let mut nxt = item.off;
        loop {
            if !by_off.contains_key(&nxt) && gap != 0 {
                let later = by_off.keys().copied().filter(|&o| nxt < o && o <= nxt + gap && o % 4 == nxt % 4).min();
                if let Some(l) = later {
                    nxt = l;
                }
            }
            let Some(&idx) = by_off.get(&nxt) else { break };
            out.push(idx);
            nxt += 4 * members[idx].elements() as u128;
        }
        return if out.len() >= 2 { out } else { vec![] };
    }
    vec![]
}

/// `_referenced(bare, block)`: per array offset the literal indexes the C names (`None`: a use is not a literal index).
fn referenced(bare: &[char], members: &[Member], block: &[usize]) -> R<BTreeMap<u128, Option<BTreeSet<u128>>>> {
    let mut used = BTreeMap::new();
    for &i in block {
        let item = &members[i];
        if !item.array() {
            continue;
        }
        let mut hits: Option<BTreeSet<u128>> = Some(BTreeSet::new());
        for u in re(&format!(r"(?<![\w.>])sp{}\b(?:\s*\[\s*(\d+)\s*\]|(\s*\[))?", item.off_text)).find_all(bare) {
            if u[4].is_some() {
                hits = None;
                break;
            }
            if u[2].is_some() {
                hits.as_mut().unwrap().insert(parse(group(bare, &u, 1), 10)?);
            }
        }
        used.insert(item.off, hits);
    }
    Ok(used)
}

/// `_layout(block, used, compact)`.
fn layout(members: &[Member], block: &[usize], used: &BTreeMap<u128, Option<BTreeSet<u128>>>, compact: bool) -> (BTreeMap<(u128, usize), usize>, usize) {
    let (mut slots, mut at) = (BTreeMap::new(), 0);
    for &b in block {
        let item = &members[b];
        for i in 0..item.elements() {
            if compact && item.array() && !used[&item.off].as_ref().unwrap().contains(&(i as u128)) {
                continue;
            }
            slots.insert((item.off, i), at);
            at += 1;
        }
    }
    (slots, at)
}

fn children(source: &[char], opening: usize, body: &[char], bare: &[char], members: &[Member], blk: &[usize], hole: bool) -> R<Vec<Text>> {
    let used = referenced(bare, members, blk)?;
    let first = &members[blk[0]];
    let gaps = blk.iter().any(|&b| {
        let it = &members[b];
        it.array() && used[&it.off].as_ref().is_some_and(|u| u.len() < it.count.unwrap())
    });
    let mut out: Vec<Text> = vec![];
    let modes: Vec<bool> = if gaps && !hole { vec![false, true] } else { vec![false] };
    for compact in modes {
        if compact && blk.iter().any(|&b| members[b].array() && used[&members[b].off].is_none()) {
            continue;
        }
        let (slots, size) = if hole {
            let mut slots = BTreeMap::new();
            for &b in blk {
                let it = &members[b];
                for i in 0..it.elements() {
                    slots.insert((it.off, i), ((it.off - first.off) / 4) as usize + i);
                }
            }
            let last = &members[*blk.last().unwrap()];
            let size = ((last.off - first.off) / 4) as usize + last.elements();
            (slots, size)
        } else {
            layout(members, blk, &used, compact)
        };
        let elem = if blk.iter().all(|&b| members[b].typ == "u32" && !members[b].pointer) { "u32" } else { "s32" };
        let buf = format!("sp{}", first.off_text);
        let mut edits: Vec<Edit> = vec![];
        for &b in blk {
            let it = &members[b];
            let rep = if it.off == first.off { cs(&format!("{}{elem} {buf}[{size}];\n", st(&it.indent))) } else { vec![] };
            edits.push((opening + it.m[0].unwrap(), opening + it.m[1].unwrap(), rep));
        }
        if hole {
            let pad = re_m(r"^[ \t]*(?:char|u8|s8)[ \t]+(?:frame_pad|pad\w*)\[\d+\];[ \t]*\n");
            for p in pad.find_all(body) {
                edits.push((opening + p[0].unwrap(), opening + p[1].unwrap(), vec![]));
            }
        }
        let mut ok = true;
        'members: for &b in blk {
            let it = &members[b];
            let uses = re(&format!(r"((?&)\s*)?(?<![\w.>])sp{}\b(?:\s*\[\s*(\d+)\s*\])?", it.off_text)).find_all(bare);
            for u in uses {
                let (s, e) = (opening + u[0].unwrap(), opening + u[1].unwrap());
                let amp = u[2].is_some();
                if it.array() {
                    if u[4].is_none() {
                        let Some(&slot) = slots.get(&(it.off, 0)) else {
                            ok = false;
                            break 'members;
                        };
                        edits.push((s, e, cs(&if slot == 0 { buf.clone() } else { format!("&{buf}[{slot}]") })));
                        continue;
                    }
                    let index = parse(group(bare, &u, 2), 10)?;
                    let slot = usize::try_from(index).ok().and_then(|i| slots.get(&(it.off, i)).copied());
                    let Some(slot) = slot else {
                        ok = false;
                        break 'members;
                    };
                    edits.push((s, e, cs(&format!("{}{buf}[{slot}]", if amp { "&" } else { "" }))));
                    continue;
                }
                let slot = slots[&(it.off, 0)];
                if amp {
                    edits.push((s, e, cs(&if slot == 0 { buf.clone() } else { format!("&{buf}[{slot}]") })));
                } else if !it.pointer {
                    edits.push((s, e, cs(&format!("{buf}[{slot}]"))));
                } else {
                    let tail = &bare[u[1].unwrap()..];
                    let head = rstrip(&bare[..u[0].unwrap()]);
                    let assign = re(r"\s*=(?!=)\s*([^;]*);").match_at(tail, 0);
                    let head_ok = matches!(head.last(), Some(';') | Some('{') | Some('}'));
                    if let (Some(a), true) = (&assign, head_ok) {
                        let value = group(tail, a, 1);
                        let value: String = super::csource::strip(value).iter().collect();
                        edits.push((s, opening + u[1].unwrap() + a[1].unwrap(), cs(&format!("{buf}[{slot}] = ({elem}) ({value});"))));
                    } else if re(r"\s*(?:[-+*/|&^]|<<|>>)=|\s*(?:\+\+|--)").match_at(tail, 0).is_some() || head.ends_with(&['+', '+']) || head.ends_with(&['-', '-']) {
                        ok = false;
                        break 'members;
                    } else {
                        let star: String = super::csource::strip(&it.star).iter().collect();
                        edits.push((s, e, cs(&format!("(({} {}) {buf}[{slot}])", it.typ, star))));
                    }
                }
            }
        }
        if !ok {
            continue;
        }
        let unique: BTreeSet<Edit> = edits.into_iter().collect();
        let mut text = source.to_vec();
        for (a, b, rep) in unique.into_iter().rev() {
            let mut next = slice(&text, 0, a).to_vec();
            next.extend(rep);
            next.extend_from_slice(super::pattern_repairs::slice_from(&text, b));
            text = next;
        }
        if text[..] != *source && !out.contains(&text) {
            out.push(text);
        }
    }
    Ok(out)
}

/// `variants(source, name)`; `Err` where Python's integers would not fit.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Ok(vec![]),
    };
    let body = slice(&clean, opening, end).to_vec();
    let mem = members(&body)?;
    let mut bare = body.clone();
    for item in &mem {
        for k in item.m[0].unwrap()..item.m[1].unwrap() {
            if !py_isspace(body[k]) {
                bare[k] = ' ';
            }
        }
    }
    let plain = block(&mem, &bare, 0);
    let mut out: Vec<Text> = vec![];
    let holed = block(&mem, &bare, GAP);
    for (blk, hole) in [(plain.clone(), false), (holed, true)] {
        if blk.is_empty() {
            continue;
        }
        if hole && blk.iter().map(|&i| mem[i].off).collect::<Vec<_>>() == plain.iter().map(|&i| mem[i].off).collect::<Vec<_>>() {
            continue;
        }
        out.extend(children(source, opening, &body, &bare, &mem, &blk, hole)?);
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    Ok(seen.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_locals_one_array.variants" => {
            let r = variants(&text(a[0]), &text(a[1])).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
