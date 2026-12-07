//! repair_localisation.py: source-bound compiler-line advice. The Python takes a `mapping` dict (and an `evidence` dict
//! around it); here the mapping is its parts: `available`, the `lines` (only entries whose `line` is an int, which is what
//! every reader keeps) and `scalar_registers` as ordered (key, value) pairs, keys being str. Domain: register keys are ASCII
//! (`str.isdigit` and `int()` are only checked for ASCII digits), register values are str; an `evidence` that is not a dict,
//! or has no `source_sha256`, is `sha = None`. Outside that the caller keeps the Python.
use super::csource::{blank, splitlines, splitlines_keep};
use super::difflib::Matcher;
use super::wave3_m_util::{count_sub, find_sub, rstrip};
use super::cs;
use std::collections::BTreeSet;

pub const LIMIT: usize = 4;
const INDEPENDENT: [&str; 2] = ["narrow_call_destination", "address_or_literal"];
const TARGETED: [&str; 8] = ["scan_load_capture", "scan_load_reuse", "dead_copy_source", "divisor_normalization_copy",
    "divisor_value_scope", "divisor_flag_split", "regional_load_reuse", "debug_statement_boundary"];

pub type Tagged = Vec<(Vec<char>, Vec<char>)>;

/// A mapping's kept parts. `registers`: `None` when absent or not a dict.
#[derive(Clone, Debug, PartialEq)]
pub struct Mapping {
    pub available: bool,
    pub lines: Vec<i64>,
    pub registers: Option<Vec<(Vec<char>, Vec<char>)>>,
}

/// hashlib.sha256(text.encode()).hexdigest()
pub fn sha256_hex(text: &[char]) -> String {
    let data: String = text.iter().collect();
    let mut msg = data.into_bytes();
    let bitlen = (msg.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 { msg.push(0); }
    msg.extend_from_slice(&bitlen.to_be_bytes());
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01,
        0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc,
        0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147,
        0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08,
        0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
        0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 { w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]); }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g; g = f; f = e; e = d.wrapping_add(t1); d = c; c = b; b = a; a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) { *x = x.wrapping_add(y); }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

fn isdigits(k: &[char]) -> bool { !k.is_empty() && k.iter().all(|c| c.is_ascii_digit()) }

/// `bind(source, mapping)`: the answer's (source_sha256, compact mapping).
pub fn bind(source: &[char], m: &Mapping) -> (String, Mapping) {
    let registers = m.registers.as_ref().map(|r| {
        r.iter().filter(|(k, _)| isdigits(k)).cloned().collect::<Vec<_>>()
    });
    (sha256_hex(source), Mapping { available: m.available, lines: m.lines.clone(), registers })
}

/// `rebase(source, extracted, mapping)`: None when `extracted` is empty or not found exactly once in `source`.
pub fn rebase(source: &[char], extracted: &[char], m: &Mapping) -> Option<(String, Mapping)> {
    if extracted.is_empty() || count_sub(source, extracted) != 1 { return None; }
    let at = find_sub(source, extracted, 0).unwrap();
    let offset = source[..at].iter().filter(|&&c| c == '\n').count() as i64;
    let lines = m.lines.iter().map(|l| l + offset).collect();
    let registers = m.registers.as_ref().map(|r| {
        let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
        for (k, v) in r.iter().filter(|(k, _)| isdigits(k)) {
            let key: Vec<char> = (k.iter().collect::<String>().parse::<i128>().unwrap() + offset as i128).to_string().chars().collect();
            match out.iter_mut().find(|(ok, _)| *ok == key) {
                Some(e) => e.1 = v.clone(),
                None => out.push((key, v.clone())),
            }
        }
        out
    });
    Some(bind(source, &Mapping { available: m.available, lines, registers }))
}

/// `lines(source, evidence)`: `sha` is evidence['source_sha256'] (None: evidence not a dict, or no such key).
pub fn lines(source: &[char], sha: Option<&str>, m: &Mapping) -> BTreeSet<i64> {
    if sha != Some(sha256_hex(source).as_str()) || !m.available { return BTreeSet::new(); }
    let n = splitlines(source).len() as i64;
    m.lines.iter().copied().filter(|&l| 1 <= l && l <= n).collect()
}

pub fn proposals(source: &[char], tagged: &Tagged, sha: Option<&str>, m: &Mapping) -> Tagged {
    let relevant = lines(source, sha, m);
    if relevant.is_empty() { return tagged.clone(); }
    let before = splitlines_keep(source);
    let mut local: Tagged = vec![];
    'outer: for (family, text) in tagged {
        if !INDEPENDENT.iter().any(|f| cs(f) == *family) { continue; }
        let after = splitlines_keep(text);
        let changes: Vec<_> = Matcher::new(&before, &after).opcodes().into_iter().filter(|op| op.0 != "equal").collect();
        if changes.len() < 2 { continue; }
        for &(_, a, b, c, d) in &changes {
            let hi = (a + 2).max(b + 1);
            if !((a + 1)..hi).any(|l| relevant.contains(&(l as i64))) { continue; }
            let left: Vec<char> = before[a..b].concat();
            let right: Vec<char> = after[c..d].concat();
            let both: Vec<char> = [left.as_slice(), right.as_slice()].concat();
            let clean = blank(&both);
            if clean.iter().any(|ch| "{}:#".contains(*ch)) || rstrip(&left).last() != Some(&';') || rstrip(&right).last() != Some(&';') { continue; }
            let item = (family.clone(), [before[..a].concat(), after[c..d].concat(), before[b..].concat()].concat());
            if !local.contains(&item) && !tagged.contains(&item) { local.push(item); }
            if local.len() >= LIMIT { break; }
        }
        if local.len() >= LIMIT { break 'outer; }
    }
    let mut result: Tagged = vec![];
    for (i, item) in tagged.iter().enumerate() {
        if i < local.len() { result.push(local[i].clone()); }
        result.push(item.clone());
    }
    if local.len() > tagged.len() { result.extend_from_slice(&local[tagged.len()..]); }
    let mut seen: Tagged = vec![];
    for it in result { if !seen.contains(&it) { seen.push(it); } }
    order(source, &seen, sha, m)
}

/// `changed_lines(source, candidate)`.
pub fn changed_lines(source: &[char], candidate: &[char]) -> BTreeSet<i64> {
    if source == candidate { return BTreeSet::new(); }
    let size = source.len().min(candidate.len());
    let prefix = (0..size).find(|&i| source[i] != candidate[i]).unwrap_or(size);
    let room = size - prefix;
    let suffix = (0..room).find(|&i| source[source.len() - 1 - i] != candidate[candidate.len() - 1 - i]).unwrap_or(room);
    let start = source[..prefix].iter().filter(|&&c| c == '\n').count() as i64 + 1;
    let end = source[..source.len() - suffix].iter().filter(|&&c| c == '\n').count() as i64 + 1;
    (start..=end).collect()
}

pub fn order(source: &[char], tagged: &Tagged, sha: Option<&str>, m: &Mapping) -> Tagged {
    let relevant = lines(source, sha, m);
    if relevant.is_empty() { return tagged.clone(); }
    let (mut near, mut broad): (Tagged, Tagged) = (vec![], vec![]);
    for item in tagged {
        let changed = if TARGETED.iter().any(|f| cs(f) == item.0) { changed_lines(source, &item.1) } else { BTreeSet::new() };
        if !changed.is_empty() && changed.len() <= 8 && changed.iter().any(|a| relevant.iter().any(|b| (a - b).abs() <= 1)) {
            near.push(item.clone());
        } else {
            broad.push(item.clone());
        }
    }
    let mut result = vec![];
    while !near.is_empty() || !broad.is_empty() {
        let k = near.len().min(3);
        result.extend(near.drain(..k));
        if !broad.is_empty() { result.push(broad.remove(0)); }
    }
    result
}

fn mapping(a: &[&str]) -> Mapping {
    use super::fmt::*;
    let registers = if a[2] == "none" { None } else {
        Some(items(a[2]).iter().map(|p| { let kv = items(p); (text(kv[0]), text(kv[1])) }).collect())
    };
    Mapping { available: boolean(a[0]), lines: items(a[1]).iter().map(|x| x.parse().unwrap()).collect(), registers }
}
fn enc_mapping(r: (String, Mapping)) -> String {
    use super::fmt::*;
    let (sha, m) = r;
    let regs = opt(m.registers.as_ref(), |r| list(r, |(k, v)| tuple(&[s(k), s(v)])));
    tuple(&[s(&cs(&sha)), b(m.available), list(&m.lines, |x| x.to_string()), regs])
}
fn tagged(a: &str) -> Tagged {
    use super::fmt::*;
    items(a).iter().map(|p| { let kv = items(p); (text(kv[0]), text(kv[1])) }).collect()
}
fn sha(a: &str) -> Option<String> { if a == "none" { None } else { Some(super::fmt::text(a).iter().collect()) } }
fn enc_tagged(r: &Tagged) -> String {
    use super::fmt::*;
    list(r, |(f, t)| tuple(&[s(f), s(t)]))
}

/// Wrapper spellings: `bind(source, available, lines, registers)`, `rebase(source, extracted, available, lines, registers)`,
/// `lines(source, sha, available, lines)`, `proposals(source, tagged, sha, available, lines)`, `order(...)` alike,
/// `changed_lines(source, candidate)`.
pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let src = || text(a[0]);
    match name {
        "repair_localisation.bind" => Some(enc_mapping(bind(&src(), &mapping(&a[1..4])))),
        "repair_localisation.rebase" => Some(opt(rebase(&src(), &text(a[1]), &mapping(&a[2..5])), enc_mapping)),
        "repair_localisation.lines" => {
            let m = mapping(&[a[2], a[3], "none"]);
            Some(wire_set(&lines(&src(), sha(a[1]).as_deref(), &m).into_iter().collect::<Vec<_>>(), |x| x.to_string()))
        }
        "repair_localisation.proposals" | "repair_localisation.order" => {
            let m = mapping(&[a[3], a[4], "none"]);
            let t = tagged(a[1]);
            let r = if name.ends_with("proposals") { proposals(&src(), &t, sha(a[2]).as_deref(), &m) } else { order(&src(), &t, sha(a[2]).as_deref(), &m) };
            Some(enc_tagged(&r))
        }
        "repair_localisation.changed_lines" => {
            Some(list(&changed_lines(&src(), &text(a[1])).into_iter().collect::<Vec<_>>(), |x| x.to_string()))
        }
        _ => None,
    }
}
