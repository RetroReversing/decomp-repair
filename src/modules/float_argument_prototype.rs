//! float_argument_prototype.py: a float passed as its bit pattern in an integer register: the callee's prototype says `f32`,
//! the call a float literal. Public: [`evidence`], [`variants`]`(source, name, header, arch, asm, flags)`, [`LIMIT`].
//! `Err(())` (answered `ni`) only where the Python raises (a literal `int(x, 0)` rejects, or one beyond 128 bits).
use super::csource::{blank, find, splitlines, strip};
use super::float_bit_argument_repairs::{float_text, prototypes};
use super::integer_repair_support::split_args;
use super::pattern_repairs::{close, finditer, group, re, slice};
use super::wave3_m_util::int0;
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "float_argument_prototype";
pub const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";
/// The last argument position read: past `$a3` they are words on the stack, at `16($sp)` and up.
const POSITIONS: i64 = 8;
const TYPE_WORDS: [&str; 9] = ["signed", "unsigned", "const", "s32", "u32", "int", "long", "M2C_UNK", "M2C_UNK32"];
const STORES: [&str; 9] = ["sw", "sb", "sh", "sd", "swc1", "sdc1", "swl", "swr", "sc"];
const ENDS_BLOCK: [&str; 18] =
    ["j", "jr", "jal", "jalr", "b", "beq", "bne", "beqz", "bnez", "blez", "bgtz", "bltz", "bgez", "bc1t", "bc1f", "beql", "bnel", "beqzl"];
const ENDS_BLOCK2: [&str; 1] = ["bnezl"];

type Evidence = BTreeMap<Text, BTreeMap<i64, BTreeSet<u128>>>;
type Copies = BTreeMap<Text, BTreeSet<i64>>;

fn hex(t: &[char]) -> u128 {
    t.iter().fold(0u128, |a, c| a.saturating_mul(16).saturating_add(c.to_digit(16).unwrap_or(0) as u128))
}

/// A float constant the target keeps in a saved register over calls and hands on from there: `lui $at, 0x3F00;
/// mtc1 $at, $f20`, then `mov.s $f12, $f20` before one call and `mfc1 $a1, $f20` before another. GCC writes that only
/// for float arguments, the first of a call included, which an integer register never shows.
#[derive(Default)]
struct Floats {
    words: BTreeMap<Text, u128>,
    held: BTreeMap<Text, u128>,
}

const FIRST_FLOAT: &str = "f12";

impl Floats {
    /// The argument register the instruction fills, with its constant.
    fn step(&mut self, op: &str, args: &[char]) -> Option<(Text, u128)> {
        let names: Vec<Text> = re(r"\$(\w+)").find_all(args).iter().map(|m| group(args, m, 1).to_vec()).collect();
        let first = names.first()?.clone();
        match op {
            "lui" => {
                let h = re(r"\$\w+\s*,\s*\(?\s*(0[xX][0-9a-fA-F]+)\s*(?:>>\s*16\s*)?\)?\s*\Z").match_at(args, 0);
                self.words.remove(&first);
                if let Some(h) = h {
                    let value = hex(&group(args, &h, 1)[2..]);
                    self.words.insert(first, if value > 0xFFFF { value } else { value << 16 });
                }
                None
            }
            "mtc1" => {
                let to = names.get(1)?.clone();
                self.held.remove(&to);
                let bits = *self.words.get(&first)?;
                self.held.insert(to, bits);
                None
            }
            "mfc1" => {
                self.words.remove(&first);
                Some((first, *self.held.get(names.get(1)?)?))
            }
            "mov.s" => {
                self.held.remove(&first);
                let bits = *self.held.get(names.get(1)?)?;
                self.held.insert(first.clone(), bits);
                (first == cs(FIRST_FLOAT) || first == cs("fa0")).then(|| (cs(FIRST_FLOAT), bits))
            }
            _ => {
                if !STORES.contains(&op) {
                    self.words.remove(&first);
                    self.held.remove(&first);
                }
                None
            }
        }
    }
    /// What a call leaves: the saved float registers.
    fn called(&mut self) {
        self.words.clear();
        self.held.retain(|r, _| r.starts_with(&['f', 's']) || r[1..].iter().collect::<String>().parse::<u32>().map_or(false, |n| n >= 20));
    }
    fn clear(&mut self) {
        self.words.clear();
        self.held.clear();
    }
}

struct State {
    registers: BTreeMap<Text, u128>,
    shared: Vec<(Text, Text)>,
}

impl State {
    fn end(&mut self, r: &[char]) {
        self.registers.remove(r);
        self.shared.retain(|(a, b)| a != r && b != r);
    }
    fn clear(&mut self) {
        self.registers.clear();
        self.shared.clear();
    }
    fn step(&mut self, op: &str, args: &[char]) {
        let commas = args.iter().filter(|&&c| c == ',').count();
        if (op == "addu" || op == "move" || op == "or")
            && !(op != "move" && commas != 2)
            && re(r"\$(a[1-3])\s*,\s*\$(a[1-3]|zero)(?:\s*,\s*\$zero)?\s*\Z").match_at(args, 0).is_some()
        {
            let h = re(r"\$(a[1-3])\s*,\s*\$(a[1-3]|zero)(?:\s*,\s*\$zero)?\s*\Z").match_at(args, 0).unwrap();
            let (to, of) = (group(args, &h, 1).to_vec(), group(args, &h, 2).to_vec());
            self.end(&to);
            if of == cs("zero") {
                self.registers.insert(to, 0);
            } else if let Some(&v) = self.registers.get(&of) {
                self.registers.insert(to.clone(), v);
                self.shared.push((of, to));
            }
            return;
        }
        if op == "lui" {
            if let Some(h) = re(r"\$(a[0-3])\s*,\s*\(?\s*(0[xX][0-9a-fA-F]+)\s*(?:>>\s*16\s*)?\)?").match_at(args, 0) {
                let r = group(args, &h, 1).to_vec();
                self.end(&r);
                let value = hex(&group(args, &h, 2)[2..]);
                let shifted = if value > 0xFFFF || args.windows(2).any(|w| w == ['>', '>']) { value >> 16 } else { value };
                self.registers.insert(r, shifted.wrapping_shl(16));
                return;
            }
        }
        if op == "ori" {
            if let Some(h) = re(r"\$(a[0-3])\s*,\s*\$(a[0-3])\s*,\s*\(?\s*(0[xX][0-9a-fA-F]+)\s*(?:&\s*0[xX][fF]{4}\s*)?\)?").match_at(args, 0) {
                let (a, b) = (group(args, &h, 1).to_vec(), group(args, &h, 2).to_vec());
                if a == b && self.registers.contains_key(&a) {
                    let v = hex(&group(args, &h, 3)[2..]) & 0xFFFF;
                    *self.registers.get_mut(&a).unwrap() |= v;
                    return;
                }
            }
        }
        if !STORES.contains(&op) {
            let first = args.split(|&c| c == ',').next().unwrap();
            for m in re(r"\$(a[0-3])\b").find_all(first) {
                let r = group(first, &m, 1).to_vec();
                self.end(&r);
            }
        }
    }
}

/// A huge "no limit" sentinel, `1e37f` or `1e30f`, which `float_text` leaves alone: one significant digit, at or above
/// 2^24, and only trusted when the target loads exactly these bits for the call.
fn sentinel_text(bits: u128) -> Option<String> {
    let exponent = (bits >> 23) & 0xFF;
    if bits > 0xFFFF_FFFF || bits >> 31 != 0 || !(0x97..0xFF).contains(&exponent) {
        return None;
    }
    let text = format!("{:.0e}", f32::from_bits(bits as u32));
    (text.parse::<f32>().ok()?.to_bits() == bits as u32).then(|| format!("{text}f"))
}

/// The constants a call passes on the stack: `lui`/`ori` into any register, then `sw $r, N($sp)` for the argument at
/// position `N / 4` before the `jal` (its delay slot included). A label or a branch forgets them.
fn stack_evidence(code: &[(String, Text)], found: &mut Evidence) {
    let lui = re(r"\$(\w+)\s*,\s*\(?\s*(0[xX][0-9a-fA-F]+)\s*(>>\s*16\s*)?\)?");
    let ori = re(r"\$(\w+)\s*,\s*\$(\w+)\s*,\s*\(?\s*(0[xX][0-9a-fA-F]+)");
    let store = re(r"\$(\w+)\s*,\s*(0[xX][0-9a-fA-F]+|\d+)\s*\(\s*\$sp\s*\)");
    let written = re(r"\s*\$(\w+)");
    let mut registers: BTreeMap<Text, u128> = BTreeMap::new();
    let mut slots: BTreeMap<i64, u128> = BTreeMap::new();
    let step = |op: &str, args: &[char], registers: &mut BTreeMap<Text, u128>, slots: &mut BTreeMap<i64, u128>| {
        if op == "sw" {
            if let Some(h) = store.match_at(args, 0) {
                let n = group(args, &h, 2);
                let offset = if n.len() > 2 && (n[1] == 'x' || n[1] == 'X') { hex(&n[2..]) } else { n.iter().fold(0, |a, c| a * 10 + c.to_digit(10).unwrap_or(0) as u128) };
                let position = (offset / 4) as i64;
                match registers.get(group(args, &h, 1)) {
                    Some(&v) if offset % 4 == 0 && (4..POSITIONS).contains(&position) => {
                        slots.insert(position, v);
                    }
                    _ => {
                        slots.remove(&position);
                    }
                }
            }
            return;
        }
        if op == "lui" {
            if let Some(h) = lui.match_at(args, 0) {
                let value = hex(&group(args, &h, 2)[2..]);
                let shifted = if value > 0xFFFF { value >> 16 } else { value };
                registers.insert(group(args, &h, 1).to_vec(), shifted.wrapping_shl(16));
                return;
            }
        }
        if op == "ori" {
            if let Some(h) = ori.match_at(args, 0) {
                if group(args, &h, 1) == group(args, &h, 2) {
                    if let Some(v) = registers.get_mut(group(args, &h, 1)) {
                        *v |= hex(&group(args, &h, 3)[2..]) & 0xFFFF;
                        return;
                    }
                }
            }
        }
        if !STORES.contains(&op) {
            if let Some(h) = written.match_at(args, 0) {
                registers.remove(group(args, &h, 1));
            }
        }
    };
    for at in 0..code.len() {
        let (op, args) = (code[at].0.as_str(), &code[at].1);
        if op == "jal" || op == "jalr" {
            if let (true, Some((o2, a2))) = (op == "jal", code.get(at + 1)) {
                step(o2, a2, &mut registers, &mut slots);
                for (&position, &v) in &slots {
                    found.entry(args.clone()).or_default().entry(position).or_default().insert(v);
                }
            }
            registers.clear();
            slots.clear();
        } else if op == "label" || ENDS_BLOCK.contains(&op) || ENDS_BLOCK2.contains(&op) {
            registers.clear();
            slots.clear();
        } else {
            step(op, args, &mut registers, &mut slots);
        }
    }
}

/// `evidence(asm, copies)`.
pub fn evidence(asm: &[char], mut copies: Option<&mut Copies>) -> Evidence {
    let mut code: Vec<(String, Text)> = vec![];
    let label = re(r"(?:\s*[.\w]+:\s*)\Z");
    let line = re(r"^\s*(?:/\*.*?\*/)?\s*([a-z][\w.]*)\s*([^\n]*)$");
    for l in splitlines(asm) {
        if label.match_at(l, 0).is_some() {
            code.push(("label".into(), vec![]));
        } else if let Some(h) = line.match_at(l, 0) {
            let op: String = group(l, &h, 1).iter().collect();
            if op != "glabel" && op != "endlabel" {
                code.push((op, strip(group(l, &h, 2)).to_vec()));
            }
        }
    }
    let mut found: Evidence = BTreeMap::new();
    let mut st = State { registers: BTreeMap::new(), shared: vec![] };
    let mut floats = Floats::default();
    for at in 0..code.len() {
        let (op, args) = (code[at].0.as_str(), &code[at].1);
        if op == "label" {
            st.clear();
            floats.clear();
        } else if op == "jal" || op == "jalr" {
            if op == "jal" {
                if at + 1 < code.len() {
                    let (o2, a2) = (code[at + 1].0.clone(), code[at + 1].1.clone());
                    st.step(&o2, &a2);
                    if let Some((to, bits)) = floats.step(&o2, &a2) {
                        st.registers.insert(to, bits);
                    }
                }
                if let Some(&v) = st.registers.get(&cs(FIRST_FLOAT)) {
                    found.entry(args.clone()).or_default().entry(0).or_default().insert(v);
                }
                for position in 1..=3i64 {
                    if let Some(&v) = st.registers.get(&cs(&format!("a{position}"))) {
                        found.entry(args.clone()).or_default().entry(position).or_default().insert(v);
                    }
                }
                if let Some(c) = copies.as_deref_mut() {
                    if !st.shared.is_empty() {
                        let e = c.entry(args.clone()).or_default();
                        for (a, b) in &st.shared {
                            e.insert(a[1].to_digit(10).unwrap() as i64);
                            e.insert(b[1].to_digit(10).unwrap() as i64);
                        }
                    }
                }
            }
            st.clear();
            floats.called();
        } else if ENDS_BLOCK.contains(&op) || ENDS_BLOCK2.contains(&op) {
            st.clear();
            floats.clear();
        } else {
            let (o, a) = (op.to_string(), args.clone());
            st.step(&o, &a);
            if let Some((to, bits)) = floats.step(&o, &a) {
                st.registers.insert(to, bits);
            }
        }
    }
    stack_evidence(&code, &mut found);
    found
}

fn bits_of(text: &[char]) -> R<Option<u128>> {
    let lit = re(r"(?:\s*(?:\(\s*(?:(?:un)?signed\s+)?(?:short|char|int|long|s8|u8|s16|u16|s32|u32)\s*\)\s*)?(-?)(0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*)\Z");
    let Some(m) = lit.match_at(text, 0) else { return Ok(None) };
    let value = int0(group(text, &m, 2))?.ok_or(())?;
    Ok(Some(if !group(text, &m, 1).is_empty() { (0u32.wrapping_sub(value as u32)) as u128 } else { value }))
}

type Calls = Vec<Vec<(usize, usize)>>;

fn calls_of(clean: &[char], callee: &[char], opening: usize, end: usize) -> Option<Calls> {
    let mut calls = vec![];
    let region = slice(clean, opening, end);
    let r = re(&format!(r"(?<![\w.>]){}\s*\(", super::escape(callee).iter().collect::<String>()));
    for h in finditer(&r, region, 0, region.len()) {
        let start = opening + h[1].unwrap() - 1;
        let c = close(clean, start, '(', ')').filter(|&c| c != 0)?;
        let args = split_args(slice(clean, start + 1, c - 1));
        calls.push(args.into_iter().map(|(a, b)| (start + 1 + a, start + 1 + b)).collect());
    }
    Some(calls)
}

struct Group {
    low: usize,
    high: usize,
    params: Vec<(usize, usize)>,
    texts: Vec<Text>,
    unlisted: bool,
    positions: Vec<(i64, Vec<(usize, usize, Text)>, bool)>,
    /// Integer parameters that only ever get 0: they are `f32` only when another argument of the call is one.
    zeros: Vec<(i64, Vec<(usize, usize, Text)>, bool)>,
}

fn apply(source: &[char], chosen: &[(&Group, BTreeSet<i64>)]) -> Text {
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for (g, indexes) in chosen {
        let retyped: BTreeSet<i64> = g.positions.iter().chain(&g.zeros).filter(|(i, _, a)| indexes.contains(i) && !*a).map(|p| p.0).collect();
        for (i, changes, _) in g.positions.iter().chain(&g.zeros) {
            if indexes.contains(i) {
                edits.extend(changes.iter().cloned());
            }
        }
        if retyped.is_empty() {
            continue;
        }
        if g.unlisted {
            let s: Vec<&str> = (0..g.texts.len() as i64).map(|i| if retyped.contains(&i) { "f32" } else { "s32" }).collect();
            edits.push((g.low, g.high, cs(&s.join(", "))));
            continue;
        }
        for &index in &retyped {
            let t = &g.texts[index as usize];
            let last = t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).last().unwrap().to_vec();
            let lead: Text = t.iter().copied().take_while(|&c| crate::scan::py_isspace(c)).collect();
            let mut rep = lead;
            rep.extend(cs("f32"));
            if !TYPE_WORDS.iter().any(|w| cs(w) == last) {
                rep.push(' ');
                rep.extend_from_slice(&last);
            }
            let p = g.params[index as usize];
            edits.push((p.0, p.1, rep));
        }
    }
    edits.sort();
    let mut text = source.to_vec();
    for (a, b, rep) in edits.iter().rev() {
        let mut out = slice(&text, 0, *a).to_vec();
        out.extend_from_slice(rep);
        out.extend_from_slice(super::pattern_repairs::slice_from(&text, *b));
        text = out;
    }
    text
}

/// `variants(source, name, header='', arch='mips', asm='', flags=())`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, asm: &[char], flags: &[Text]) -> R<Vec<(String, Text)>> {
    let has = |f: &str| flags.iter().any(|x| *x == cs(f));
    if arch != Some(&cs("mips")[..]) || ["-m64", "-mgp64", "-mabi=64", "-mabi=n32", "-mabi=eabi"].iter().any(|f| has(f)) {
        return Ok(vec![]);
    }
    let mut copies: Copies = BTreeMap::new();
    let seen: Evidence = if asm.is_empty() { BTreeMap::new() } else { evidence(asm, Some(&mut copies)) };
    if seen.is_empty() && !(has("-mgp32") || has("-mabi=32")) {
        return Ok(vec![]);
    }
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = slice(&clean, span.0, span.1).iter().position(|&c| c == '{').map(|p| span.0 + p) else { return Ok(vec![]) };
    let hdr = blank(header);
    let elsewhere: BTreeSet<Text> = re(&format!(r"\b({IDENT})\s*\(")).find_all(&hdr).iter().map(|m| group(&hdr, m, 1).to_vec()).collect();
    let mut groups: Vec<(Text, Group)> = vec![];
    let floating = re(r"\b(?:f32|f64|float|double)\b");
    let integer_param = re(&format!(
        r"(?:\s*(?:(?:signed|unsigned|const)\s+)*(?:s32|u32|int|long|M2C_UNK|M2C_UNK32|unsigned)(?:\s+{IDENT})?\s*)\Z"
    ));
    for (callee, (low, high)) in prototypes(&clean, span) {
        if callee == name || elsewhere.contains(&callee) || (!seen.is_empty() && !seen.contains_key(&callee)) {
            continue;
        }
        let params: Vec<(usize, usize)> = split_args(slice(&clean, low, high)).into_iter().map(|(a, b)| (low + a, low + b)).collect();
        let mut texts: Vec<Text> = params.iter().map(|&(a, b)| slice(&clean, a, b).to_vec()).collect();
        let unlisted = strip(slice(&clean, low, high)).is_empty();
        if texts.iter().any(|t| re(r"\b(?:f64|double)\b").search(t, 0).is_some() || t.windows(3).any(|w| w == ['.', '.', '.'])) {
            continue;
        }
        let Some(calls) = calls_of(&clean, &callee, opening, span.1).filter(|c| !c.is_empty()) else { continue };
        if unlisted {
            let lens: BTreeSet<usize> = calls.iter().map(|a| a.len()).collect();
            if lens.len() != 1 {
                continue;
            }
            texts = vec![cs("s32"); calls[0].len()];
        }
        if calls.iter().any(|a| a.len() != texts.len()) {
            continue;
        }
        let (mut positions, mut zeros) = (vec![], vec![]);
        let first = seen.get(&callee).map_or(false, |m| m.contains_key(&0));
        for index in if first { 0 } else { 1 }..POSITIONS {
            let iu = index as usize;
            // behind a float first argument the second is not in $a1
            if iu >= texts.len() || (index == 1 && (first || floating.search(&texts[0], 0).is_some())) {
                continue;
            }
            let already = re(r"\b(?:f32|float)\b").search(&texts[iu], 0).is_some();
            if !already && integer_param.match_at(&texts[iu], 0).is_none() {
                continue;
            }
            let (mut changes, mut useful, mut broke) = (vec![], false, false);
            for args in &calls {
                let (a, b) = args[iu];
                let bits = bits_of(slice(&clean, a, b))?;
                let text = bits.and_then(|b| {
                    let loaded = seen.get(&callee).and_then(|m| m.get(&index)).map_or(false, |s| s.contains(&b));
                    float_text(b).or_else(|| if loaded { sentinel_text(b) } else { None })
                });
                let ok_bits = match (bits, &text) {
                    (Some(bv), Some(_)) => !(bv != 0 && !seen.is_empty() && !seen.get(&callee).and_then(|m| m.get(&index)).map_or(false, |s| s.contains(&bv))),
                    _ => false,
                };
                if !ok_bits {
                    broke = true;
                    break;
                }
                let bv = bits.unwrap();
                useful |= bv != 0 || copies.get(&callee).map_or(false, |s| s.contains(&index));
                let mut t = if clean.get(a) == Some(&' ') { vec![' '] } else { vec![] };
                t.extend(cs(&text.unwrap()));
                changes.push((a, b, t));
            }
            if !broke && useful {
                positions.push((index, changes, already));
            } else if !broke && !already {
                // Not useful means every call passes 0 here.
                zeros.push((index, changes, already));
            }
        }
        if !positions.is_empty() {
            groups.push((callee, Group { low, high, params, texts, unlisted, positions, zeros }));
        }
    }
    let whole: Vec<(&Group, BTreeSet<i64>)> = groups.iter().map(|(_, g)| (g, g.positions.iter().map(|p| p.0).collect())).collect();
    let (mut result, mut singles): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
    // A float zero passed in an integer register beside a float one: `setVec3(out, 0, 0, 1.0f)` compiles `move $a1, $zero`
    // where the target has `mtc1 $zero; mfc1 $a1`.
    if whole.iter().any(|(g, _)| !g.zeros.is_empty()) {
        let all: Vec<(&Group, BTreeSet<i64>)> =
            whole.iter().map(|(g, indexes)| (*g, indexes.iter().copied().chain(g.zeros.iter().map(|p| p.0)).collect())).collect();
        result.push(apply(source, &all));
    }
    if whole.len() > 1 {
        result.push(apply(source, &whole));
    }
    for entry in &whole {
        if entry.1.len() > 1 {
            result.push(apply(source, &[(entry.0, entry.1.clone())]));
        }
        for &index in &entry.1 {
            singles.push(apply(source, &[(entry.0, [index].into_iter().collect())]));
        }
    }
    result.extend(singles);
    let mut unique: Vec<Text> = vec![];
    for t in result {
        if t != source && !unique.contains(&t) {
            unique.push(t);
        }
    }
    Ok(unique.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_argument_prototype.variants" => {
            if a.len() != 6 || a[0] == "none" || a[1] == "none" || a[2] == "none" || a[4] == "none" {
                return Some("ni".into());
            }
            let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
            let flags: Vec<Text> = if a[5] == "none" { vec![] } else { items(a[5]).iter().map(|x| text(x)).collect() };
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref(), &text(a[4]), &flags).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_huge_sentinel_the_target_loads_is_written_as_its_literal() {
        let source = cs("void begin(void *, s32, u32);\n\nvoid f(void *o) {\n    begin(o, 1, 0x7CF0BDC2);\n}\n");
        let asm = cs("glabel f\n/* 0 */  lui     $a2, (0x7CF0BDC2 >> 16)\n/* 4 */  ori     $a2, $a2, (0x7CF0BDC2 & 0xFFFF)\n/* 8 */  jal     begin\n/* C */  nop\n");
        let found = variants(&source, &cs("f"), &cs(""), Some(&cs("mips")), &asm, &[cs("-mgp32")]).unwrap();
        let first: String = found[0].1.iter().collect();
        assert!(first.contains("begin(void *, s32, f32);"), "{first}");
        assert!(first.contains("begin(o, 1, 1e37f);"), "{first}");
    }

    #[test]
    fn a_float_constant_stored_to_the_stack_argument_becomes_float() {
        let source = cs("void draw(s32 *, s32, s32, s32, u32);\n\nvoid f(s32 *o) {\n    draw(o, 1, 2, 3, 0x40200000);\n}\n");
        let asm = cs("glabel f\n/* 0 */  lui     $t6, 0x4020\n/* 4 */  jal     draw\n/* 8 */   sw      $t6, 0x10($sp)\n");
        let found = variants(&source, &cs("f"), &cs(""), Some(&cs("mips")), &asm, &[cs("-mgp32")]).unwrap();
        let first: String = found[0].1.iter().collect();
        assert!(first.contains("draw(s32 *, s32, s32, s32, f32);"), "{first}");
        assert!(first.contains("draw(o, 1, 2, 3, 2.5f);"), "{first}");
    }

    #[test]
    fn a_constant_kept_in_a_saved_float_register_is_a_float_for_each_call() {
        let source = cs("void fade(s32);\nvoid other(s32);\nvoid stop(s32, f32);\n\nvoid f(void) {\n    fade(0x3F000000);\n    other(3);\n    stop(0x161, 0x3F000000);\n}\n");
        let asm = cs("glabel f\n/* 0 */  lui     $at, (0x3F000000 >> 16)\n/* 4 */  mtc1    $at, $fs0\n/* 8 */  nop\n/* C */  jal     fade\n/* 10 */  mov.s   $fa0, $fs0\n/* 14 */  jal     other\n/* 18 */  addiu   $a0, $zero, 0x3\n/* 1C */  mfc1    $a1, $fs0\n/* 20 */  nop\n/* 24 */  jal     stop\n/* 28 */  addiu   $a0, $zero, 0x161\n");
        let found = variants(&source, &cs("f"), &cs(""), Some(&cs("mips")), &asm, &[cs("-mgp32")]).unwrap();
        let first: String = found[0].1.iter().collect();
        assert!(first.contains("void fade(f32);") && first.contains("fade(0.5f);"), "{first}");
        assert!(first.contains("void other(s32);") && first.contains("other(3);"), "{first}");
        assert!(first.contains("stop(0x161, 0.5f);"), "{first}");
        // a label between: another way in may bring another value
        let cut = cs(&asm.iter().collect::<String>().replace("/* 14 */", ".L14:\n/* 14 */"));
        let found = variants(&source, &cs("f"), &cs(""), Some(&cs("mips")), &cut, &[cs("-mgp32")]).unwrap();
        assert!(found.iter().all(|v| !v.1.iter().collect::<String>().contains("0x161, 0.5f")));
    }

    #[test]
    fn zeros_beside_a_float_argument_become_float_too() {
        let source = cs("void *setVec3(s32 *, s32, s32, s32);\n\nvoid f(s32 *out) {\n    setVec3(out, 0, 0, 0x3F800000);\n}\n");
        let asm = cs("glabel f\n/* 0 */  lui     $a3, 0x3f80\n/* 4 */  jal     setVec3\n/* 8 */  nop\n");
        let found = variants(&source, &cs("f"), &cs(""), Some(&cs("mips")), &asm, &[cs("-mgp32")]).unwrap();
        let first: String = found[0].1.iter().collect();
        assert!(first.contains("setVec3(s32 *, f32, f32, f32);"), "{first}");
        assert!(first.contains("setVec3(out, 0.0f, 0.0f, 1.0f);"), "{first}");
    }
}
