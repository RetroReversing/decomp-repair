//! stack_argument_tail.py: trailing zero (or constant) arguments a call lacks, read from the words the target stores
//! above its register arguments. Complete; `None` (`ni`) where Python raises (`int(x, 0)` on a leading-zero decimal or
//! a value over 128 bits, a failed `_arguments`).
use super::csource::{blank, splitlines};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::wave3_m_util::{find_sub, grp, int0, strip};
use super::cs;
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "stack_argument_tail";
const MAXIMUM: usize = 40;

type Fail = ();

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn full(p: &str) -> Regex {
    re(&format!(r"(?:{p})\Z"))
}

/// `int(text, 0)` for `-?(0x[0-9a-fA-F]+|\d+)`; `Err` where Python raises (or the value passes 128 bits).
fn py_int0(text: &[char]) -> Result<i128, Fail> {
    let (neg, digits) = if text.first() == Some(&'-') { (true, &text[1..]) } else { (false, text) };
    let v = int0(digits)?.ok_or(())?;
    let v = i128::try_from(v).map_err(|_| ())?;
    Ok(if neg { -v } else { v })
}

struct Res {
    call: Regex,
    branch: Regex,
    store: Regex,
    load: Regex,
    saved: Regex,
    immediate: Regex,
    writes: Regex,
    jump: Regex,
}

fn res() -> Res {
    Res {
        call: re(&format!(r"\bjal\s+({IDENT})")),
        branch: re(r"\b(?:jalr?|jr|j|b[a-z0-9]*)\s"),
        store: re(r"\bsw\s+\$(\w+)\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)"),
        load: re(r"\blw\s+\$(\w+)\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)"),
        saved: full(r"ra|fp|s[0-8]"),
        immediate: re(r"\b(?:addiu|ori|li)\s+\$(\w+)\s*,\s*(?:\$zero\s*,\s*)?(-?(?:0x[0-9a-fA-F]+|\d+))\s*$"),
        writes: re(r"^\s*(?!sw\b|sb\b|sh\b|swc1\b|b|j|nop)\w+\s+\$(\w+)\s*,"),
        jump: re(r"\b(?:jalr?|jr)\s"),
    }
}

struct Block {
    callee: Text,
    block: Vec<Text>,
    start: usize,
}

struct Calls {
    blocks: Vec<Block>,
    saves: Vec<(Text, u128)>,
    lines: Vec<Text>,
}

fn calls(asm: &[char], r: &Res) -> Result<Calls, Fail> {
    let lines: Vec<Text> = splitlines(asm)
        .into_iter()
        .filter(|l| !strip(l).is_empty() && !super::wave3_m_util::rstrip(l).ends_with(&[':']))
        .map(|l| l.to_vec())
        .collect();
    let mut saves: Vec<(Text, u128)> = vec![];
    for line in &lines {
        if let Some(h) = r.load.search(line, 0) {
            let reg = grp(line, &h, 1).unwrap();
            if r.saved.match_at(reg, 0).is_some() {
                saves.push((reg.to_vec(), int0(grp(line, &h, 2).unwrap())?.ok_or(())?));
            }
        }
    }
    let mut blocks = vec![];
    for (index, line) in lines.iter().enumerate() {
        let Some(call) = r.call.search(line, 0) else { continue };
        let mut earlier: Vec<Text> = vec![];
        for before in lines[..index].iter().rev() {
            if r.branch.search(before, 0).is_some() {
                break;
            }
            earlier.push(before.clone());
        }
        let n = earlier.len();
        earlier.reverse();
        if let Some(next) = lines.get(index + 1) {
            earlier.push(next.clone());
        }
        blocks.push(Block { callee: grp(line, &call, 1).unwrap().to_vec(), block: earlier, start: index - n });
    }
    Ok(Calls { blocks, saves, lines })
}

type Words = Vec<(u128, Text)>;

fn set_found<T>(found: &mut Vec<(Text, T)>, callee: &[char], v: T) {
    match found.iter_mut().find(|(k, _)| k == callee) {
        Some(slot) => slot.1 = v,
        None => found.push((callee.to_vec(), v)),
    }
}

fn target_words(asm: &[char], r: &Res) -> Result<Vec<(Text, Words)>, Fail> {
    let c = calls(asm, r)?;
    let mut found: Vec<(Text, Words)> = vec![];
    for b in &c.blocks {
        let mut stores: Vec<(u128, Text)> = vec![];
        for text in b.block.iter().rev() {
            if let Some(h) = r.store.search(text, 0) {
                let reg = grp(text, &h, 1).unwrap();
                let off = int0(grp(text, &h, 2).unwrap())?.ok_or(())?;
                if !c.saves.iter().any(|(sr, so)| sr == reg && *so == off) && !stores.iter().any(|(k, _)| *k == off) {
                    stores.push((off, reg.to_vec()));
                }
            }
        }
        let mut words: Words = vec![];
        let mut offset = 0x10u128;
        while let Some((_, reg)) = stores.iter().find(|(k, _)| *k == offset) {
            if words.len() >= MAXIMUM {
                break;
            }
            words.push((offset / 4, reg.clone()));
            offset += 4;
        }
        let have = found.iter().find(|(k, _)| *k == b.callee).map_or(0, |(_, w)| w.len());
        if words.len() > have {
            set_found(&mut found, &b.callee, words);
        }
    }
    Ok(found)
}

fn target_constants(asm: &[char], r: &Res) -> Result<Vec<(Text, Vec<(u128, i128)>)>, Fail> {
    let c = calls(asm, r)?;
    let mut found: Vec<(Text, Vec<(u128, i128)>)> = vec![];
    for b in &c.blocks {
        let mut values: Vec<(u128, i128)> = vec![];
        for (at, text) in b.block.iter().enumerate() {
            let Some(h) = r.store.search(text, 0) else { continue };
            let reg = grp(text, &h, 1).unwrap();
            let off = int0(grp(text, &h, 2).unwrap())?.ok_or(())?;
            if c.saves.iter().any(|(sr, so)| sr == reg && *so == off) || reg == cs("zero").as_slice() {
                continue;
            }
            for before in c.lines[..b.start + at].iter().rev() {
                if r.jump.search(before, 0).is_some() {
                    break;
                }
                if let Some(imm) = r.immediate.search(before, 0) {
                    if grp(before, &imm, 1).unwrap() == reg {
                        let v = py_int0(grp(before, &imm, 2).unwrap())?;
                        let key = off / 4;
                        match values.iter_mut().find(|(k, _)| *k == key) {
                            Some(slot) => slot.1 = v,
                            None => values.push((key, v)),
                        }
                        break;
                    }
                }
                if let Some(w) = r.writes.search(before, 0) {
                    if grp(before, &w, 1).unwrap() == reg {
                        break;
                    }
                }
            }
        }
        let have = found.iter().find(|(k, _)| *k == b.callee).map_or(0, |(_, w)| w.len());
        if values.len() > have {
            set_found(&mut found, &b.callee, values);
        }
    }
    Ok(found)
}

/// `_arguments(clean, opening)`: `(position of the closing parenthesis, argument count)`.
fn arguments(clean: &[char], opening: usize) -> Option<(usize, usize)> {
    let (mut depth, mut commas) = (0i64, 0usize);
    for at in opening..clean.len() {
        let c = clean[at];
        if "([{".contains(c) {
            depth += 1;
        } else if ")]}".contains(c) {
            depth -= 1;
            if depth == 0 {
                let inner = &clean[opening + 1..at.max(opening + 1)];
                return Some((at, if !strip(inner).is_empty() { commas + 1 } else { 0 }));
            }
        } else if c == ',' && depth == 1 {
            commas += 1;
        }
    }
    None
}

fn float_zeros(clean: &[char], opening: usize, closing: usize) -> Vec<(usize, usize)> {
    let fz = full(r"\(\s*(?:float|double|f32|f64)\s*\)\s*0(?:\.0*)?[fF]?|0\.0*[fF]?");
    let (mut found, mut end) = (vec![], closing);
    while end > opening {
        let (mut depth, mut at) = (0i64, end - 1);
        while at > opening && (depth != 0 || clean[at] != ',') {
            depth += ")]}".contains(clean[at]) as i64 - "([{".contains(clean[at]) as i64;
            at -= 1;
        }
        let text = &clean[at + 1..end];
        let value = strip(text);
        if fz.match_at(value, 0).is_some() {
            let start = at + 1 + find_sub(text, value, 0).unwrap_or(0);
            found.push((start, start + value.len()));
        } else if value != ['0'] {
            break;
        }
        end = at;
    }
    found
}

fn literal(v: i128) -> String {
    if v > 9 { format!("{v:#x}") } else { v.to_string() }
}

fn widen(part: &View, callee: &[char], extra: usize) -> Vec<Edit> {
    let pat = re_m(&format!(r"^[^\n(){{}};]*?(?<![\w.>]){}\s*\(([^)]*)\)\s*;", st(callee)));
    let head = &part.clean[..part.opening];
    let Some(hit) = pat.search(head, 0) else { return vec![] };
    let inner = grp(head, &hit, 1).unwrap();
    let t = strip(inner);
    if t.is_empty() || t == cs("void").as_slice() || inner.windows(3).any(|w| w == ['.', '.', '.']) {
        return vec![];
    }
    let at = hit[3].unwrap();
    vec![(at, at, cs(&", s32".repeat(extra)))]
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let r = res();
    let mut spans: Vec<Edit> = vec![];
    let constants = target_constants(asm, &r).ok()?;
    let region = &part.clean[part.opening..part.end];
    for (callee, words) in target_words(asm, &r).ok()? {
        let total = words.iter().map(|w| w.0).max().map_or(0, |m| m as usize + 1);
        let pat = re(&format!(r"(?<![\w.>]){}\s*\(", st(&callee)));
        for call in pat.find_all(region) {
            let paren = part.opening + call[1].unwrap() - 1;
            let Some((closing, count)) = arguments(&part.clean, paren) else { continue };
            for (start, end) in float_zeros(&part.clean, paren, closing) {
                let mut cut = part.clean[..start].to_vec();
                cut.push(')');
                let index = arguments(&cut, paren)?.1 as i128 - 1;
                if index >= 4 && words.iter().any(|(k, v)| *k as i128 == index && v == &cs("zero")) {
                    spans.push((start, end, cs("0")));
                }
            }
            if 4 <= count && count < total {
                let mut missing: Vec<Option<String>> = vec![];
                for index in count..total {
                    let zero = words.iter().find(|(k, _)| *k == index as u128).map(|w| w.1 == cs("zero"));
                    if zero? {
                        missing.push(Some("0".to_string()));
                    } else {
                        let c = constants.iter().find(|(k, _)| *k == callee).and_then(|(_, v)| v.iter().find(|(k, _)| *k == index as u128)).map(|(_, v)| literal(*v));
                        missing.push(c);
                    }
                }
                if missing.iter().all(|m| m.is_some()) {
                    let text: String = missing.iter().map(|m| format!(", {}", m.as_ref().unwrap())).collect();
                    spans.push((closing, closing, cs(&text)));
                    for span in widen(&part, &callee, total - count) {
                        if !spans.contains(&span) {
                            spans.push(span);
                        }
                    }
                }
            }
        }
    }
    if spans.is_empty() {
        return Some(vec![]);
    }
    let first = edit(source, &spans);
    let mut result = vec![(FAMILY.to_string(), first.clone())];
    let clean = blank(&first);
    let pad = re_m(&format!(r"^[ \t]*volatile\s+(?:unsigned\s+)?{IDENT}\s+({IDENT})\s*;[ \t]*\n"));
    let mut pads: Vec<Edit> = vec![];
    for h in finditer(&pad, &clean, 0, clean.len()) {
        let n = st(grp(&clean, &h, 1).unwrap());
        if re(&format!(r"\b{n}\b")).find_all(&clean).len() == 1 {
            pads.push((h[0].unwrap(), h[1].unwrap(), vec![]));
        }
    }
    if !pads.is_empty() {
        result.push((FAMILY.to_string(), edit(&first, &pads)));
    }
    let _ = py_isspace;
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_argument_tail.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
