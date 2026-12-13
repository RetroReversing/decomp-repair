//! named_symbol_block_copy.py: m2c's copies of constant data into stack scalars, written back as block copies.
//! `None` (hand back to Python): a stack slot or a `sw` offset that Python's `int` reads in a way the Rust does not
//! (more than 64 bits, a decimal with a leading zero).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::wave3_m_util::int0;
use super::cs;
use std::collections::{BTreeMap, BTreeSet, HashMap};

type Text = Vec<char>;

const FAMILY: &str = "named_symbol_block_copy";

fn sizes() -> Vec<(&'static str, usize)> {
    let mut v = vec![
        ("signed char", 1), ("unsigned char", 1), ("unsigned short", 2), ("unsigned int", 4), ("s8", 1), ("u8", 1), ("char", 1),
        ("s16", 2), ("u16", 2), ("short", 2), ("s32", 4), ("u32", 4), ("f32", 4), ("int", 4), ("float", 4), ("M2C_UNK", 4),
        ("M2C_UNK8", 1), ("M2C_UNK16", 2), ("M2C_UNK32", 4),
    ];
    v.sort_by(|a, b| b.0.len().cmp(&a.0.len())); // stable: ties keep their order, as `sorted(..., reverse=True)`
    v
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn hex(t: &[char]) -> Option<u64> {
    u64::from_str_radix(&st(t), 16).ok()
}

struct Copy {
    start: usize,
    end: usize,
    indent: Text,
    slot: u64,
    value: Text,
    text: Text,
}

struct Point {
    start: usize,
    end: usize,
    pointer: Text,
    symbol: Text,
}

fn points(clean: &[char], opening: usize, end: usize) -> Vec<Point> {
    let p = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*=[ \t]*&(D_\w+)[ \t]*;[ \t]*\n"));
    finditer(&p, clean, opening, end)
        .iter()
        .map(|m| Point { start: m[0].unwrap(), end: m[1].unwrap(), pointer: group(clean, m, 1).to_vec(), symbol: group(clean, m, 2).to_vec() })
        .collect()
}



fn runs(
    clean: &[char],
    opening: usize,
    end: usize,
    symbols: &HashMap<Text, (u64, u64)>,
    slots: &BTreeMap<u64, (usize, usize)>,
    tp: &str,
) -> Option<(Vec<(u64, u64, Text, Vec<usize>)>, Vec<Copy>, Vec<(Text, Vec<Text>)>)> {
    let mut pointers: Vec<(Text, Vec<Text>)> = vec![];
    for h in points(clean, opening, end) {
        match pointers.iter_mut().find(|(p, _)| *p == h.pointer) {
            Some((_, set)) => {
                if !set.contains(&h.symbol) {
                    set.push(h.symbol)
                }
            }
            None => pointers.push((h.pointer, vec![h.symbol])),
        }
    }
    let copy_re = re_m(&format!(
        r"^([ \t]*)sp([0-9A-F]+)[ \t]*=[ \t]*(?:\([ \t]*(?:{tp})[ \t]*\)[ \t]*)?(\(\*{IDENT}\)|\*{IDENT}|{IDENT})[ \t]*;[ \t]*\n"
    ));
    let mut reads: Vec<Copy> = vec![];
    for m in finditer(&copy_re, clean, opening, end) {
        let raw = group(clean, &m, 3);
        let mut value: Option<Text> = {
            let a = raw.iter().position(|c| !"()".contains(*c));
            match a {
                None => Some(vec![]),
                Some(a) => {
                    let b = raw.iter().rposition(|c| !"()".contains(*c)).unwrap();
                    Some(raw[a..=b].to_vec())
                }
            }
        };
        if value.as_ref().unwrap().first() == Some(&'*') {
            let name = value.unwrap()[1..].to_vec();
            value = match pointers.iter().find(|(p, _)| *p == name) {
                Some((_, set)) if set.len() == 1 => Some(set[0].clone()),
                _ => None,
            };
        }
        let slot = hex(group(clean, &m, 2))?;
        if let Some(v) = value {
            if symbols.contains_key(&v) && slots.contains_key(&slot) {
                reads.push(Copy {
                    start: m[0].unwrap(),
                    end: m[1].unwrap(),
                    indent: group(clean, &m, 1).to_vec(),
                    slot,
                    value: v,
                    text: slice(clean, m[0].unwrap(), m[1].unwrap()).to_vec(),
                });
            }
        }
    }
    let mut out = vec![];
    let mut k = 0;
    while k < reads.len() {
        let (slot, symbol) = (reads[k].slot, reads[k].value.clone());
        let (address, width) = symbols[&symbol];
        let mut run = vec![k];
        let mut size = width;
        for f in k + 1..reads.len() {
            let last = *run.last().unwrap();
            if reads[f].start != reads[last].end || reads[f].slot != slot + size || symbols[&reads[f].value].0 != address + size {
                break;
            }
            run.push(f);
            size += symbols[&reads[f].value].1;
        }
        let n = run.len();
        if n > 1 && size > 2 && slot % 4 == 0 {
            out.push((slot, size, symbol, run));
        }
        k += n;
    }
    Some((out, reads, pointers))
}

impl Default for Copy {
    fn default() -> Self {
        Copy { start: 0, end: 0, indent: vec![], slot: 0, value: vec![], text: vec![] }
    }
}

/// `variants(source, name, asm='')`; `None`: hand back to Python.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if !source.windows(2).any(|w| w == ['D', '_']) {
        return Some(vec![]);
    }
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let sz = sizes();
    let tp: String = sz.iter().map(|x| x.0).collect::<Vec<_>>().join("|");
    let mut symbols: HashMap<Text, (u64, u64)> = HashMap::new();
    let ext = re_m(&format!(r"^[ \t]*extern[ \t]+({tp})[ \t]+(D_(?:\w+_)?([0-9A-F]{{8}}))[ \t]*;"));
    for m in ext.find_all(clean) {
        let ty = st(group(clean, &m, 1));
        let size = sz.iter().find(|x| x.0 == ty).unwrap().1 as u64;
        symbols.insert(group(clean, &m, 2).to_vec(), (hex(group(clean, &m, 3))?, size));
    }
    let decl = re_m(&format!(r"^[ \t]*(?:{tp})[ \t]+sp([0-9A-F]+);(?:[ \t]*/\*[^\n]*\*/)?[ \t]*\n"));
    let mut slots: BTreeMap<u64, (usize, usize)> = BTreeMap::new();
    for m in finditer(&decl, clean, opening, end) {
        slots.insert(hex(group(clean, &m, 1))?, (m[0].unwrap(), m[1].unwrap()));
    }
    let (runs, copies_all, pointers) = runs(clean, opening, end, &symbols, &slots, &tp)?;
    if runs.is_empty() {
        return Some(vec![]);
    }
    let mut longest: BTreeMap<u64, u64> = BTreeMap::new();
    for (slot, size, _, _) in &runs {
        let e = longest.entry(*slot).or_insert(0);
        *e = (*e).max(*size);
    }
    let mut absorbed: BTreeSet<u64> = BTreeSet::new();
    for (&base, &size) in &longest {
        for &slot in slots.keys() {
            if base <= slot && slot < base + size {
                absorbed.insert(slot);
            }
        }
    }
    let copy_idx: Vec<usize> = runs.iter().flat_map(|r| r.3.iter().copied()).collect();
    let region = slice(clean, opening, end);
    for &slot in &absorbed {
        let declaration = slots[&slot];
        let uses = re(&format!(r"(?<![\w.>])((?&)\s*)?sp{slot:X}\b")).find_all(region);
        for u in uses {
            let at = opening + u[0].unwrap();
            if (declaration.0 <= at && at < declaration.1) || copy_idx.iter().any(|&c| copies_all[c].start <= at && at < copies_all[c].end) {
                continue;
            }
            if !longest.contains_key(&slot) || u[2].is_none() {
                return Some(vec![]);
            }
        }
    }
    let mut others: BTreeSet<u64> = BTreeSet::new();
    let any = re_m(r"^[ \t]*(?:struct[ \t]+)?[A-Za-z_]\w*[ \t*]+sp([0-9A-F]+)\b[^;\n(]*;");
    for m in any.find_all(region) {
        let v = hex(group(region, &m, 1))?;
        if !absorbed.contains(&v) {
            others.insert(v);
        }
    }
    let mut saves: Vec<u128> = vec![];
    for m in re(r"\bsw\s+\$(?:s[0-7]|fp|ra)\s*,\s*(0x[0-9A-Fa-f]+|\d+)\(\$sp\)").find_all(asm) {
        match int0(group(asm, &m, 1)) {
            Ok(Some(v)) => saves.push(v),
            _ => return None,
        }
    }
    let mut edits: Vec<Edit> = vec![];
    for (&base, &size) in &longest {
        let mut following: Vec<u64> = others.iter().chain(longest.keys()).copied().filter(|&s| s >= base + size).collect();
        if following.is_empty() {
            following = saves.iter().filter(|&&o| o >= (base + size) as u128).map(|&o| o as u64).collect();
        }
        let room = following.iter().min().map_or(size, |m| m - base);
        let head = slots[&base];
        let line = slice(source, head.0, head.1);
        let n = line.iter().take_while(|c| **c == ' ' || **c == '\t').count();
        let mut r = line[..n].to_vec();
        r.extend(cs(&format!("s32 sp{base:X}[{}];\n", (room + 3) / 4)));
        edits.push((head.0, head.1, r));
    }
    for &slot in &absorbed {
        if !longest.contains_key(&slot) {
            let d = slots[&slot];
            edits.push((d.0, d.1, vec![]));
        }
    }
    for (base, size, symbol, run) in &runs {
        let first = &copies_all[run[0]];
        let last = &copies_all[*run.last().unwrap()];
        let mut r = first.indent.clone();
        r.extend(cs(&format!("__builtin_memcpy(&sp{base:X}, &{}, {size});\n", st(symbol))));
        edits.push((first.start, last.end, r));
    }
    for (pointer, _) in &pointers {
        let p = st(pointer);
        let word = re(&format!(r"\b{p}\b"));
        let spans = copy_idx.iter().filter(|&&c| word.search(&copies_all[c].text, 0).is_some()).count();
        if spans == 0 {
            continue;
        }
        let sets: Vec<Point> = points(clean, opening, end).into_iter().filter(|h| h.pointer == *pointer).collect();
        let declared = re_m(&format!(r"^[ \t]*(?:{tp}|void)[ \t]*\*[ \t]*{p}[ \t]*;[ \t]*\n")).search(region, 0);
        let uses = word.find_all(region).len();
        if let Some(d) = declared {
            if uses == spans + sets.len() + 1 {
                for h in &sets {
                    edits.push((h.start, h.end, vec![]));
                }
                edits.push((opening + d[0].unwrap(), opening + d[1].unwrap(), vec![]));
            }
        }
    }
    Some(vec![(FAMILY.to_string(), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "named_symbol_block_copy.variants" => match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".to_string()),
        },
        _ => Some("ni".to_string()),
    }
}
