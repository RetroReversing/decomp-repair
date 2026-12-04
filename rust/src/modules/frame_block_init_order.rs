//! frame_block_init_order.py: a stack block filled for a call, rebuilt whole as one array with its stores in slot order.
//! `None` ("keep the Python") where Python would raise or an integer would not fit an i128, and where
//! stack_locals_one_array's own integers would not (its `Err`).
use super::cs;
use super::csource::{blank, find, strip, sub};
use super::pattern_repairs::{close, finditer, group, py_int, re, re_m, slice, slice_from, span};
use super::stack_locals_one_array;
use super::{rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet, HashMap};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "frame_block_init_order";
const LIMIT: usize = 8;

const CAST: &str = r"(?:\(\s*[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*\s*\**\s*\)\s*)*";

fn ch(s: &str) -> Text {
    s.chars().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn buffer_re() -> Regex {
    re_m(r"^[ \t]*[su]32[ \t]+(sp([0-9A-Fa-f]+))\[(\d+)\][ \t]*;")
}

fn full(p: &str, flags: u32, t: &[char]) -> Option<Vec<Option<usize>>> {
    rx(&[&ch(&format!(r"(?:{p})\Z"))], flags).match_at(t, 0)
}

/// `int(text, 0)` for `0x..` hex or decimal digits (a leading zero before other digits raises in Python).
fn int0(t: &[char]) -> R<i128> {
    if t.len() > 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(&t[2..], 16).ok_or(());
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return Err(());
    }
    py_int(t, 10).ok_or(())
}

fn body(source: &[char], name: &[char]) -> Option<(Text, usize, usize)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let end = close(&clean, opening, '{', '}').filter(|&e| e != 0)?;
    Some((clean, opening, end))
}

fn region(clean: &[char], opening: usize, end: usize, buf: &[char]) -> Option<(usize, usize)> {
    let head = re_m(&format!(r"^[ \t]*(?:do\s*\{{\s*)?{}\[\d+\]\s*=(?!=)", st(buf)));
    let first = head.search(&clean[..end.min(clean.len())], opening)?;
    let call = re_m(&format!(r"^[ \t]*[^;\n{{}}]*\b[A-Za-z_]\w*\s*\(\s*(?:[^;{{}}()]*,\s*)?{}\s*[,)]", st(buf)));
    let c = call.search(&clean[..end.min(clean.len())], first[0].unwrap())?;
    Some((first[0].unwrap(), c[0].unwrap()))
}

fn statements(text: &[char]) -> Option<Vec<(Text, Text)>> {
    let text = sub(&re(r"\bdo\s*\{|\}\s*while\s*\(\s*0\s*\)\s*;"), text, &[' ']);
    if text.contains(&'{') || text.contains(&'}') {
        return None;
    }
    let mut parts: Vec<Text> = text.split(|&c| c == ';').map(|p| strip(p).to_vec()).collect();
    if !parts.pop().unwrap().is_empty() {
        return None;
    }
    let assign = r"([A-Za-z_]\w*(?:\[\d+\])?)\s*=(?!=)\s*(.+)";
    let side = re(r"\+\+|--|(?<![=!<>])=(?!=)");
    let call = re(r"\b[A-Za-z_]\w*\s*\(");
    let mut result = vec![];
    for part in parts {
        let hit = full(assign, DOTALL, &part)?;
        let (lhs, rhs) = (group(&part, &hit, 1), group(&part, &hit, 2));
        if call.search(rhs, 0).is_some() || side.search(rhs, 0).is_some() {
            return None;
        }
        let mut norm: Text = vec![];
        for w in rhs.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
            if !norm.is_empty() {
                norm.push(' ');
            }
            norm.extend_from_slice(w);
        }
        result.push((lhs.to_vec(), norm));
    }
    Some(result)
}

struct Placer<'a> {
    group: &'a [(Text, Text)],
    locals: &'a BTreeSet<Text>,
    order: Vec<(Text, Text)>,
    seen: BTreeSet<usize>,
    busy: BTreeSet<usize>,
}

impl Placer<'_> {
    fn place(&mut self, i: usize) -> bool {
        if self.seen.contains(&i) {
            return true;
        }
        if self.busy.contains(&i) {
            return false;
        }
        self.busy.insert(i);
        let reads: BTreeSet<Text> = re(r"(?<![\w.>])[A-Za-z_]\w*")
            .find_all(&self.group[i].1)
            .iter()
            .map(|m| self.group[i].1[m[0].unwrap()..m[1].unwrap()].to_vec())
            .collect();
        for other in 0..self.group.len() {
            let lhs = &self.group[other].0;
            let needed = reads.contains(lhs) && (self.locals.contains(lhs) || other < i);
            if needed && other != i && !self.place(other) {
                return false;
            }
        }
        if self.locals.contains(&self.group[i].0) && reads.contains(&self.group[i].0) {
            return false;
        }
        self.seen.insert(i);
        self.order.push(self.group[i].clone());
        true
    }
}

fn ordered(group: &[(Text, Text)], locals: &BTreeSet<Text>) -> Option<Vec<(Text, Text)>> {
    let mut defined: BTreeMap<&Text, usize> = BTreeMap::new();
    for (i, (lhs, _)) in group.iter().enumerate() {
        if locals.contains(lhs) {
            if defined.contains_key(lhs) {
                return None;
            }
            defined.insert(lhs, i);
        }
    }
    let mut p = Placer { group, locals, order: vec![], seen: BTreeSet::new(), busy: BTreeSet::new() };
    for i in 0..group.len() {
        if !p.place(i) {
            return None;
        }
    }
    Some(p.order)
}

fn chained(group: &[(Text, Text)], locals: &BTreeSet<Text>) -> Option<Vec<(Text, Text)>> {
    for i in 0..group.len().saturating_sub(1) {
        let ((temp, value), (target, copy)) = (&group[i], &group[i + 1]);
        if locals.contains(temp) && copy == temp && !locals.contains(target) && !target.contains(&'[') {
            let mut out = group[..i].to_vec();
            let mut rhs = ch("(");
            rhs.extend_from_slice(temp);
            rhs.extend(ch(" = "));
            rhs.extend_from_slice(value);
            rhs.push(')');
            out.push((target.clone(), rhs));
            out.extend_from_slice(&group[i + 2..]);
            return Some(out);
        }
    }
    None
}

fn slot_of(buf: &[char], lhs: &[char]) -> R<Option<i128>> {
    match full(&format!(r"{}\[(\d+)\]", st(buf)), 0, lhs) {
        Some(m) => Ok(Some(py_int(group(lhs, &m, 1), 10).ok_or(())?)),
        None => Ok(None),
    }
}

fn rebuilt(source: &[char], name: &[char], buf: &[char], base: i128, asm: &[char]) -> R<Vec<Text>> {
    let Some((clean, opening, end)) = body(source, name) else { return Ok(vec![]) };
    let declared = finditer(&buffer_re(), &clean, opening, end).into_iter().find(|m| group(&clean, m, 1) == buf);
    let region = region(&clean, opening, end, buf);
    let (Some(declared), Some(region)) = (declared, region) else { return Ok(vec![]) };
    let Some(statements) = statements(slice(&clean, region.0, region.1)) else { return Ok(vec![]) };
    if statements.is_empty() {
        return Ok(vec![]);
    }
    let constant = format!(r"{CAST}(?:\(\s*&\s*\w+\s*\)|&\s*\w+|-?(?:0x[0-9A-Fa-f]+|\d+)[uUlL]*)");
    let mut constants: BTreeMap<i128, Text> = BTreeMap::new();
    let mut group_: Vec<(Text, Text)> = vec![];
    let mut slots: Vec<i128> = vec![];
    let word = re(&format!(r"(?<![\w.>]){}\b", st(buf)));
    for (lhs, rhs) in statements {
        let slot = slot_of(buf, &lhs)?;
        if let Some(s) = slot {
            if slots.contains(&s) {
                return Ok(vec![]);
            }
            slots.push(s);
        }
        if slot.is_some() && full(&constant, 0, &rhs).is_some() {
            constants.insert(slot.unwrap(), rhs);
        } else if word.search(&rhs, 0).is_some() {
            return Ok(vec![]);
        } else {
            group_.push((lhs, rhs));
        }
    }
    if constants.len() < 4 {
        return Ok(vec![]);
    }
    let locals: BTreeSet<Text> = re_m(r"^[ \t]*[A-Za-z_][\w ]*?[ \t*]+([A-Za-z_]\w*)\s*;")
        .find_all(slice(&clean, opening, region.0))
        .iter()
        .map(|m| group(slice(&clean, opening, region.0), m, 1).to_vec())
        .collect();
    let Some(group_) = ordered(&group_, &locals) else { return Ok(vec![]) };
    let mut computed: Vec<i128> = vec![];
    for (lhs, _) in &group_ {
        if let Some(s) = slot_of(buf, lhs)? {
            computed.push(s);
        }
    }
    if !group_.is_empty() && computed.is_empty() {
        return Ok(vec![]);
    }
    let anchor = computed.iter().min().copied();
    let mut ascending: Vec<i128> = constants.keys().copied().collect();
    ascending.extend(anchor);
    ascending.sort();
    let mut seen: HashMap<i128, usize> = HashMap::new();
    let store = re(r"\bsw\s+\$?\w+\s*,\s*(0x[0-9A-Fa-f]+|\d+)\(\s*\$?sp\s*\)");
    for (position, hit) in store.find_all(asm).iter().enumerate() {
        seen.entry(int0(group(asm, hit, 1))?).or_insert(position);
    }
    let mut turned = ascending.clone();
    for i in 0..turned.len().saturating_sub(1) {
        let (low, high) = (turned[i], turned[i + 1]);
        let pair = (constants.get(&low), constants.get(&high));
        let (Some(a), Some(b)) = pair else { continue };
        if a == &ch("0") || b == &ch("0") {
            continue;
        }
        if let (Some(x), Some(y)) = (seen.get(&(base + 4 * low)), seen.get(&(base + 4 * high))) {
            if y < x {
                turned.swap(i, i + 1);
            }
        }
    }
    let size = py_int(group(&clean, &declared, 3), 10).ok_or(())?;
    let save = re(r"\bsw\s+\$?(?:ra|s[0-7]|fp)\s*,\s*(0x[0-9A-Fa-f]+|\d+)\(\s*\$?sp\s*\)");
    let mut saves = vec![];
    for hit in save.find_all(asm) {
        saves.push(int0(group(asm, &hit, 1))?);
    }
    let room = saves.iter().min().map_or(0, |&m| (m - base).div_euclid(4));
    let sizes = if size < room && room <= size + 4 { vec![room] } else { vec![size] };
    let tail = slice_from(&clean, region.0);
    let indent: Text = tail.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
    let middle_chained = chained(&group_, &locals);
    let mut out: Vec<Text> = vec![];
    let (count_start, count_end) = span(&declared, 3);
    for order in [&turned, &ascending] {
        for middle in [&middle_chained, &Some(group_.clone())] {
            let Some(middle) = middle else { continue };
            let mut block: Text = vec![];
            let mut line = |l: Text, block: &mut Text| {
                block.extend_from_slice(&indent);
                block.extend(l);
                block.push('\n');
            };
            for &slot in order {
                if Some(slot) == anchor {
                    for (lhs, rhs) in middle {
                        let mut l = lhs.clone();
                        l.extend(ch(" = "));
                        l.extend_from_slice(rhs);
                        l.push(';');
                        line(l, &mut block);
                    }
                } else {
                    let mut l = buf.to_vec();
                    l.extend(ch(&format!("[{slot}] = ")));
                    l.extend_from_slice(&constants[&slot]);
                    l.push(';');
                    line(l, &mut block);
                }
            }
            for count in &sizes {
                let mut text = slice(source, 0, region.0).to_vec();
                text.extend_from_slice(&block);
                text.extend_from_slice(slice_from(source, region.1));
                let mut t2 = slice(&text, 0, count_start).to_vec();
                t2.extend(ch(&count.to_string()));
                t2.extend_from_slice(slice_from(&text, count_end));
                if t2 != source && !out.contains(&t2) {
                    out.push(t2);
                }
            }
        }
    }
    Ok(out)
}

/// `variants(source, name, asm)`; `Err`: keep the Python.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> R<Vec<(String, Text)>> {
    if asm.is_empty() || body(source, name).is_none() {
        return Ok(vec![]);
    }
    let mut out: Vec<Text> = vec![];
    let merged: Vec<Text> = stack_locals_one_array::variants(source, name)?.into_iter().map(|(_, t)| t).collect();
    let mut candidates: Vec<Text> = merged.into_iter().take(1).collect();
    candidates.push(source.to_vec());
    for candidate in candidates {
        let (clean, opening, end) = body(&candidate, name).ok_or(())?;
        for hit in finditer(&buffer_re(), &clean, opening, end) {
            let off = py_int(group(&clean, &hit, 2), 16).ok_or(())?;
            for text in rebuilt(&candidate, name, group(&clean, &hit, 1), off, asm)? {
                if text != source && !out.contains(&text) {
                    out.push(text);
                }
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out.truncate(LIMIT);
    Ok(out.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_block_init_order.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2])).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
