//! field_snapshot_copies.py: stage field copies in the order of a straight-line MIPS target.
//! Public: `applies(asm)` and `rewrite(source, name, asm, header)`. `None` (`ni`) only where the Python raises (a number beyond
//! `i128`, or `abi_register_names` handing back).
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{group, re};
use super::{cs, escape};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const REG: &str = r"\$(?:v[01]|a[0-3]|t[0-9])";
const PREFIX: &str = "__repair_field_snapshot";
const FIELD: &str = "M2C_FIELD";

fn reloc() -> String {
    format!(r"({IDENT})(?: \+ (?:({NUMBER})|\(({NUMBER}) & 0xFFFF\)))?")
}

fn full(p: &str, t: &[char]) -> Option<Caps> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

fn opt<'a>(t: &'a [char], m: &Caps, k: usize) -> Option<&'a [char]> {
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

fn txt(t: &[char]) -> String { t.iter().collect() }

/// A parsed `HIGH` or `LOW` match: `(op, reg, symbol, address offset, base)`.
struct Reloc {
    op: Text,
    reg: Text,
    base: Text,
    address: (Text, i128),
}

/// `HIGH.fullmatch(text)`: groups reg, symbol, plain, masked.
fn high(t: &[char]) -> Option<Option<Reloc>> {
    let p = format!(r"lui (\$at|{REG}), %hi\({}\)", reloc());
    let Some(m) = full(&p, t) else { return Some(None) };
    let off = opt(t, &m, 3).or(opt(t, &m, 4));
    let n = match off { Some(o) => integer(o)?, None => 0 };
    Some(Some(Reloc { op: vec![], reg: group(t, &m, 1).to_vec(), base: vec![], address: (group(t, &m, 2).to_vec(), n) }))
}

/// `LOW.fullmatch(text)`: groups op, reg, symbol, plain, masked, base.
fn low(t: &[char]) -> Option<Option<Reloc>> {
    let p = format!(r"(lw|sh|sw) ({REG}), %lo\({}\)\((\$at|{REG})\)", reloc());
    let Some(m) = full(&p, t) else { return Some(None) };
    let off = opt(t, &m, 4).or(opt(t, &m, 5));
    let n = match off { Some(o) => integer(o)?, None => 0 };
    Some(Some(Reloc { op: group(t, &m, 1).to_vec(), reg: group(t, &m, 2).to_vec(), base: group(t, &m, 6).to_vec(), address: (group(t, &m, 3).to_vec(), n) }))
}

/// `_relocation(high, low, op)`: the `LOW` match when the pair is one relocated access of kind `op`.
fn relocation(h: &[char], l: &[char], op: &str) -> Option<Option<Reloc>> {
    let (top, bottom) = (high(h)?, low(l)?);
    if let (Some(t), Some(b)) = (top, bottom) {
        if txt(&b.op) == op && t.reg == b.base && t.address == b.address {
            return Some(Some(b));
        }
    }
    Some(None)
}

type Schedule = (&'static str, Option<(Text, i128)>, Vec<i128>, Vec<(usize, (Text, i128))>, Vec<(bool, usize)>);

/// `_schedule(asm)`: `(kind, pointer, loads, stores, sequence)`; the outer `None` is `ni`. `sequence` entries are
/// `(is_load, slot)`.
fn schedule(asm: &[char]) -> Option<Option<Schedule>> {
    let has = |n: &str| asm.windows(n.chars().count()).any(|w| w.iter().copied().eq(n.chars()));
    if !has("lui") || !has("%hi(") || !(has("lhu") || has("lw")) {
        return Some(None);
    }
    let mut lines: Vec<Text> = vec![];
    for line in lines_of(asm)? {
        if line.starts_with(&cs("glabel ")) || line.starts_with(&cs("endlabel ")) { continue; }
        lines.push(line.split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' '));
    }
    if !(7..=21).contains(&lines.len()) || lines[lines.len() - 2] != cs("jr $ra") {
        return Some(None);
    }
    let pointer = relocation(&lines[0], &lines[1], "lw")?;
    if let Some(p) = &pointer {
        if p.reg != p.base { return Some(None); }
    }
    let base: Text = match &pointer { Some(p) => p.reg.clone(), None => cs("$a0") };
    let (read, write, kind, width): (&str, &str, &'static str, i128) = if pointer.is_some() { ("lhu", "sh", "u16", 2) } else { ("lw", "sw", "s32", 4) };
    let n = lines.len();
    let mut work: Vec<Text> = lines[if pointer.is_some() { 2 } else { 0 }..n - 2].to_vec();
    work.push(lines[n - 1].clone());
    let lines = work;

    let load_re = format!(r"(lw|lhu) ({REG}), ({NUMBER})?\(({REG})\)");
    let mut pending: Vec<(Text, usize)> = vec![];
    let mut loads: Vec<i128> = vec![];
    let mut stores: Vec<(usize, (Text, i128))> = vec![];
    let mut sequence: Vec<(bool, usize)> = vec![];
    let mut base_replaced = false;
    let mut i = 0;
    while i < lines.len() {
        if let Some(m) = full(&load_re, &lines[i]) {
            let reg = group(&lines[i], &m, 2).to_vec();
            let offset = match opt(&lines[i], &m, 3) { Some(o) => integer(o)?, None => 0 };
            if txt(group(&lines[i], &m, 1)) != read || group(&lines[i], &m, 4) != base.as_slice() || base_replaced
                || pending.iter().any(|(r, _)| *r == reg) || offset % width != 0
            {
                return Some(None);
            }
            base_replaced = reg == base;
            let slot = loads.len();
            loads.push(offset);
            pending.push((reg, slot));
            sequence.push((true, slot));
            i += 1;
        } else {
            let store = if i + 1 < lines.len() { relocation(&lines[i], &lines[i + 1], write)? } else { None };
            let Some(store) = store else { return Some(None) };
            if store.base != cs("$at") { return Some(None); }
            let Some(at) = pending.iter().position(|(r, _)| *r == store.reg) else { return Some(None) };
            let (_, slot) = pending.remove(at);
            stores.push((slot, store.address));
            sequence.push((false, slot));
            i += 2;
        }
    }
    let distinct_loads = { let mut v = loads.clone(); v.sort(); v.dedup(); v.len() };
    let distinct_stores = { let mut v: Vec<&(Text, i128)> = stores.iter().map(|(_, a)| a).collect(); v.sort(); v.dedup(); v.len() };
    if !pending.is_empty() || !(2..=6).contains(&loads.len()) || distinct_loads != loads.len() || distinct_stores != stores.len()
        || sequence[sequence.len() - 1].0
    {
        return Some(None);
    }
    if (0..sequence.len() - 1).all(|i| sequence[i].0 != sequence[i + 1].0) {
        return Some(None);
    }
    Some(Some((kind, pointer.map(|p| p.address), loads, stores, sequence)))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> Option<bool> {
    Some(schedule(asm)?.is_some())
}

/// `rewrite(source, name, asm, header='')`: bind each loaded value to its original store before moving either operation.
/// The outer `None` is `ni`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Option<Text>> {
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    let has = |t: &[char], n: &str| t.windows(n.chars().count()).any(|w| w.iter().copied().eq(n.chars()));
    if !has(source, FIELD) || has(&both, PREFIX) { return Some(None); }
    let Some((kind, pointer, loads, stores, sequence)) = schedule(asm)? else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    let parameters = if pointer.is_some() { "void".to_string() } else { format!(r"void\s*\*\s*({IDENT})") };
    let sig = re(&format!(r"\bvoid\s+{}\s*\(\s*{parameters}\s*\)\s*$", txt(&escape(name))));
    let Some(signature) = sig.search(&part.clean[..part.opening], 0) else { return Some(None) };
    let base = if pointer.is_some() {
        format!(r"{FIELD}\(&({IDENT}), void \*\*, ({NUMBER})\)")
    } else {
        txt(&escape(group(&part.clean, &signature, 1)))
    };
    let assignment = format!(
        r"\s*({FIELD}\(&({IDENT}), {kind} \*, ({NUMBER})\))\s*=\s*((?:\({kind}\) )?{FIELD}\({base}, {kind} \*, ({NUMBER})\))\s*"
    );
    let field_group = if pointer.is_some() { 7 } else { 5 };
    let start = part.opening + 1;
    let Some(end) = part.clean[start..part.end.min(part.clean.len())].iter().rposition(|c| *c == '}').map(|p| p + start) else { return None };
    let parts: Vec<&[char]> = part.clean[start..end].split(|c| *c == ';').collect();
    if parts.len() != loads.len() + 1 || parts[parts.len() - 1].iter().any(|c| !crate::scan::py_isspace(*c)) {
        return Some(None);
    }
    // address -> (dest text, value text, field value)
    let mut updates: Vec<((Text, i128), (Text, Text, i128))> = vec![];
    for line in &parts[..parts.len() - 1] {
        let Some(m) = full(&assignment, line) else { return Some(None) };
        if let Some((psym, poff)) = &pointer {
            if group(line, &m, 5) != psym.as_slice() || integer(group(line, &m, 6))? != *poff { return Some(None); }
        }
        let address = (group(line, &m, 2).to_vec(), integer(group(line, &m, 3))?);
        if updates.iter().any(|(a, _)| *a == address) { return Some(None); }
        let field = integer(group(line, &m, field_group))?;
        updates.push((address, (group(line, &m, 1).to_vec(), group(line, &m, 4).to_vec(), field)));
    }
    for (slot, dest) in &stores {
        match updates.iter().find(|(a, _)| a == dest) {
            Some((_, (_, _, field))) if *field == loads[*slot] => {}
            _ => return Some(None),
        }
    }
    let mut lines: Vec<String> = (0..loads.len()).map(|slot| format!("    {kind} {PREFIX}{slot};")).collect();
    lines.push(String::new());
    for (is_load, slot) in &sequence {
        let dest = &stores.iter().find(|(s, _)| s == slot).unwrap().1;
        let (d, v, _) = &updates.iter().find(|(a, _)| a == dest).unwrap().1;
        let local = format!("{PREFIX}{slot}");
        if *is_load {
            lines.push(format!("    {local} = {};", txt(v)));
        } else {
            lines.push(format!("    {} = {local};", txt(d)));
        }
    }
    let replacement = cs(&format!("\n{}\n", lines.join("\n")));
    Some(Some(edit(source, &[(start, end, replacement)])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_snapshot_copies.applies" => applies(&text(a[0])).map(b),
        "field_snapshot_copies.rewrite" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &header).map(|r| opt(r, |t| s(&t)))
        }
        _ => None,
    }
}
