//! loaded_stack_arguments.py: the arguments a call lacks when the target copies them from the caller's records to the
//! stack. Complete; `None` (`ni`) where Python raises (`int(x, 0)` on a leading-zero decimal) or a value passes 128 bits.
use super::csource::{blank, rfind_char, rfind_str, splitlines};
use super::integer_repair_support::{calls, edit, split_args, view, View, IDENT};
use super::pattern_repairs::{re, re_m, slice, Edit};
use super::wave3_m_util::{grp, int0, rstrip, strip};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
type Val = (usize, i128, bool);

const FAMILY: &str = "loaded_stack_arguments";
const MAXIMUM: usize = 16;
const ARGUMENTS: [&str; 4] = ["a0", "a1", "a2", "a3"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `int(text, 0)` for `-?(0x[0-9a-fA-F]+|\d+)`; `None` where Python raises or the value passes 128 bits.
fn pyint0(text: &[char]) -> Option<i128> {
    let (neg, digits) = if text.first() == Some(&'-') { (true, &text[1..]) } else { (false, text) };
    let v = i128::try_from(int0(digits).ok()??).ok()?;
    Some(if neg { -v } else { v })
}

struct Res {
    call: Regex,
    branch: Regex,
    store_sp: Regex,
    load_sp: Regex,
    jalr: Regex,
    load: Regex,
    store: Regex,
    write: Regex,
    unconditional: Regex,
}

fn res() -> Res {
    Res {
        call: re(&format!(r"\bjal\s+({IDENT})")),
        branch: re(r"\b(?:jalr?|jr|j|b[a-z0-9]*)\s"),
        store_sp: re(r"\bsw\s+\$(\w+)\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)"),
        load_sp: re(r"\blw\s+\$(\w+)\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)"),
        jalr: re(r"\bjalr?\s"),
        load: re(r"\b(lw|lwc1)\s+\$(\w+)\s*,\s*(-?(?:0x[0-9a-fA-F]+|\d+))?\s*\(\$(\w+)\)"),
        store: re(r"\b(?:sw|swc1)\s+\$(\w+)\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)"),
        write: re(r"\b(?!(?:sw|sb|sh|swl|swr|sd|swc1|sdc1|jal|jr|j|nop)\b)(?!b)[a-z][\w.]*\s+\$(\w+)\s*,"),
        unconditional: re(r"\b(?:jr|j|b)\s"),
    }
}

fn written(r: &Res, line: &[char]) -> Option<Text> {
    r.write.search(line, 0).map(|h| grp(line, &h, 1).unwrap().to_vec())
}

struct Block {
    callee: Text,
    block: Vec<Text>,
    start: usize,
}

/// `stack_argument_tail._calls`: (the blocks, the prologue's saves, every line); `None` where Python raises.
fn call_blocks(asm: &[char], r: &Res) -> Option<(Vec<Block>, Vec<(Text, u128)>, Vec<Text>)> {
    let lines: Vec<Text> = splitlines(asm)
        .into_iter()
        .filter(|l| !strip(l).is_empty() && !rstrip(l).ends_with(&[':']))
        .map(|l| l.to_vec())
        .collect();
    // saves are only compared by membership; the slot value is read for its `int(.., 0)` (which may raise)
    let saved = re(r"(?:ra|fp|s[0-8])\Z");
    let mut saves: Vec<(Text, u128)> = vec![];
    for line in &lines {
        if let Some(h) = r.load_sp.search(line, 0) {
            let reg = grp(line, &h, 1).unwrap();
            if saved.match_at(reg, 0).is_some() {
                saves.push((reg.to_vec(), int0(grp(line, &h, 2).unwrap()).ok()??));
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
    Some((blocks, saves, lines))
}

type Words = Vec<(usize, Val)>;

fn target_loads_inner(asm: &[char], r: &Res) -> Option<Vec<(Text, Words)>> {
    let (blocks, saves, lines) = call_blocks(asm, r)?;
    let mut found: Vec<(Text, Words)> = vec![];
    for b in &blocks {
        let start = b.start;
        if lines[..start].iter().any(|l| r.jalr.search(l, 0).is_some()) {
            continue;
        }
        let entry = lines.iter().position(|l| r.branch.search(l, 0).is_some()).unwrap_or(lines.len());
        let mut clobbered: Vec<Option<Text>> = vec![];
        for l in &lines[..(entry + 2).min(start)] {
            let w = written(r, l);
            if !clobbered.contains(&w) {
                clobbered.push(w);
            }
        }
        let mut block: &[Text] = &b.block;
        if start > 0 && r.unconditional.search(&lines[start - 1], 0).is_some() {
            block = &block[1.min(block.len())..];
        }
        let mut values: Vec<(Text, Option<Val>)> = vec![];
        let mut stores: Vec<(i128, Option<Val>)> = vec![];
        let mut registers: Vec<(usize, Option<Val>)> = vec![];
        let get = |values: &Vec<(Text, Option<Val>)>, k: &[char]| values.iter().find(|(n, _)| n == k).and_then(|(_, v)| *v);
        for text in block {
            if let Some(h) = r.store.search(text, 0) {
                let reg = grp(text, &h, 1).unwrap();
                let off = int0(grp(text, &h, 2).unwrap()).ok()??;
                if !saves.iter().any(|(sr, so)| sr == reg && *so == off) {
                    let off = off as i128;
                    let v = get(&values, reg);
                    match stores.iter_mut().find(|(k, _)| *k == off) {
                        Some(slot) => slot.1 = v,
                        None => stores.push((off, v)),
                    }
                    continue;
                }
            }
            let Some(w) = written(r, text) else { continue };
            let mut value = None;
            if let Some(h) = r.load.search(text, 0) {
                let base = grp(text, &h, 4).unwrap();
                let arg = ARGUMENTS.iter().position(|a| cs(a) == base);
                if let Some(ai) = arg {
                    if !clobbered.contains(&Some(base.to_vec())) {
                        let off = match grp(text, &h, 3) {
                            Some(t) => pyint0(t)?,
                            None => 0,
                        };
                        value = Some((ai, off, grp(text, &h, 1).unwrap() == cs("lwc1").as_slice()));
                    }
                }
            }
            match values.iter_mut().find(|(n, _)| *n == w) {
                Some(slot) => slot.1 = value,
                None => values.push((w.clone(), value)),
            }
            if !clobbered.contains(&Some(w.clone())) {
                clobbered.push(Some(w.clone()));
            }
            if let Some(ai) = ARGUMENTS.iter().position(|a| cs(a) == w) {
                match registers.iter_mut().find(|(k, _)| *k == ai) {
                    Some(slot) => slot.1 = value,
                    None => registers.push((ai, value)),
                }
            }
        }
        let mut words: Words = registers.iter().filter(|(i, v)| *i != 0 && v.is_some()).map(|(i, v)| (*i, v.unwrap())).collect();
        let mut offset: i128 = 0x10;
        while let Some(Some(v)) = stores.iter().find(|(k, _)| *k == offset).map(|(_, v)| *v) {
            if (offset / 4) as usize >= MAXIMUM {
                break;
            }
            words.push(((offset / 4) as usize, v));
            offset += 4;
        }
        let have = found.iter().find(|(k, _)| *k == b.callee).map_or(0, |(_, w)| w.len());
        if words.iter().any(|(k, _)| *k == 4) && words.len() > have {
            match found.iter_mut().find(|(k, _)| *k == b.callee) {
                Some(slot) => slot.1 = words,
                None => found.push((b.callee.clone(), words)),
            }
        }
    }
    Some(found)
}

/// `target_loads(asm)`: `None` where Python raises.
pub fn target_loads(asm: &[char]) -> Option<Vec<(Text, Words)>> {
    target_loads_inner(asm, &res())
}

fn parameters(part: &View, name: &[char]) -> Vec<Text> {
    let pat = re(&format!(r"\b{}\s*\(([^(){{}};]*)\)\s*$", st(&escape(name))));
    let head_text = &part.clean[..part.opening];
    let Some(head) = pat.find_all(head_text).into_iter().last() else { return vec![] };
    let inner = grp(head_text, &head, 1).unwrap();
    let floating = re(r"\b(?:float|double|f32|f64)\b");
    let ident = re(&format!(r"({IDENT})\s*$"));
    let mut names = vec![];
    for (a, b) in split_args(inner) {
        let text = strip(&inner[a..b]);
        let Some(id) = ident.search(text, 0) else { break };
        let star = text.contains(&'*');
        let long = text.windows(9).any(|w| w == cs("long long").as_slice());
        if text == cs("void").as_slice() || (!star && (floating.search(text, 0).is_some() || long)) {
            break;
        }
        names.push(grp(text, &id, 1).unwrap().to_vec());
    }
    names.truncate(4);
    names
}

fn hex(v: i128) -> String {
    if v < 0 { format!("-{:#x}", -v) } else { format!("{v:#x}") }
}

fn spelled(parameter: &[char], offset: i128, floating: bool) -> Text {
    cs(&format!("*({} *)((char *){} + {})", if floating { "float" } else { "int" }, st(parameter), hex(offset)))
}

fn child(part: &View, source: &[char], name: &[char], callee: &[char], words: &Words, names: &[Text], header: &[char], retype: bool) -> Option<Text> {
    let word = |i: usize| words.iter().find(|(k, _)| *k == i).map(|(_, v)| *v);
    let total = words.iter().map(|(k, _)| *k).max().unwrap() + 1;
    let floating = words.iter().any(|(k, v)| *k >= 4 && v.2);
    let mut spans: Vec<Edit> = vec![];
    let mut counts: Vec<usize> = vec![];
    let mut first: Vec<Text> = vec![];
    for (start, end) in calls(part, callee) {
        let arguments: Vec<(usize, usize)> = split_args(slice(&part.clean, start, end)).into_iter().map(|(a, b)| (start + a, start + b)).collect();
        let count = arguments.len();
        if !(1 <= count && count < total) || !(count..total).all(|i| word(i).is_some()) {
            return None;
        }
        if !counts.contains(&count) {
            counts.push(count);
        }
        if first.is_empty() {
            first = arguments.iter().map(|&(a, b)| strip(slice(source, a, b)).to_vec()).collect();
        }
        let mut added = String::new();
        for i in count..total {
            let w = word(i).unwrap();
            added.push_str(&format!(", {}", st(&spelled(&names[w.0], w.1, w.2))));
        }
        spans.push((end, end, cs(&added)));
        for index in 1..count.min(4) {
            if retype {
                if let Some(w) = word(index) {
                    let (a, b) = arguments[index];
                    let s = slice(source, a, b);
                    let lead = s.len() - super::wave3_m_util::lstrip(s).len();
                    spans.push((a + lead, b, spelled(&names[w.0], w.1, true)));
                }
            }
        }
    }
    if counts.len() != 1 {
        return None;
    }
    let count = counts[0];
    let kind = |index: usize, old: Text| -> Text {
        if let Some(w) = word(index) {
            if index >= count || (retype && index < 4) {
                return cs(if w.2 || (retype && floating) { "float" } else { "int" });
            }
        }
        old
    };
    let head = &part.clean[..part.opening];
    let proto = re_m(&format!(r"^[ \t]*(?:{IDENT}[ \t*]+)+{}\s*\(([^(){{}};]*)\)\s*;", st(&escape(callee))));
    if let Some(p) = proto.find_all(head).into_iter().next() {
        let text = grp(head, &p, 1).unwrap();
        let mut old: Vec<Text> = split_args(text).into_iter().map(|(a, b)| strip(&text[a..b]).to_vec()).collect();
        if text.windows(3).any(|w| w == ['.', '.', '.']) {
            return None;
        }
        if old.is_empty() || (old.len() == 1 && old[0] == cs("void")) {
            old = first.iter().map(|v| cs(if v.first() == Some(&'&') { "void *" } else { "int" })).collect();
        }
        if old.len() != count {
            return None;
        }
        let types: Vec<String> = (0..total).map(|i| st(&kind(i, if i < count { old[i].clone() } else { vec![] }))).collect();
        spans.push((p[2].unwrap(), p[3].unwrap(), cs(&types.join(", "))));
    } else if re(&format!(r"\b{}\b", st(&escape(callee)))).search(&blank(header), 0).is_some() {
        return None;
    } else {
        let types: Vec<String> = (0..total)
            .map(|i| st(&kind(i, cs(if i < count && first[i].first() == Some(&'&') { "void *" } else { "int" }))))
            .collect();
        let found = rfind_str(&part.clean, name, part.opening);
        let nl = if found >= 0 { rfind_char(&part.clean, '\n', found as usize) } else { rfind_char(&part.clean, '\n', part.clean.len().saturating_sub(1)) };
        let at = (nl + 1) as usize;
        spans.push((at, at, cs(&format!("void {}({});\n", st(callee), types.join(", ")))));
    }
    Some(edit(source, &spans))
}

/// `variants(source, name, asm, header='')`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let names = parameters(&part, name);
    let mut result: Vec<(String, Text)> = vec![];
    for (callee, words) in target_loads(asm)? {
        if words.iter().any(|(_, v)| v.0 >= names.len()) {
            continue;
        }
        let floating = words.iter().any(|(k, v)| *k >= 4 && v.2);
        let tries: &[bool] = if floating { &[false, true] } else { &[false] };
        for &retype in tries {
            if let Some(c) = child(&part, source, name, &callee, &words, &names, header, retype) {
                if !c.is_empty() && !result.iter().any(|(f, t)| f == FAMILY && *t == c) {
                    result.push((FAMILY.to_string(), c));
                }
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loaded_stack_arguments.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "loaded_stack_arguments.target_loads" => {
            let r = target_loads(&text(a[0]))?;
            Some(list(&r, |(k, w)| {
                format!("[{},{}]", s(k), list(w, |(i, v)| format!("[{},({},{},{})]", i, v.0, v.1, b(v.2))))
            }))
        }
        _ => None,
    }
}
