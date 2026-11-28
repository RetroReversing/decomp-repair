//! lifetime_donor_ranking.py: rank safe donor locals using unambiguous same-input compiler source-line evidence only.
use super::later_local_phases::Node;
use super::{cs, rx};
use crate::pyre::MULTILINE;
use crate::scan::py_isspace;

/// A JSON-like value as the Python reads it from the evidence dict.
#[derive(Clone, Debug)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i128),
    Str(Vec<char>),
    List(Vec<Value>),
    Dict(Vec<(Vec<char>, Value)>),
}

impl Value {
    fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Int(n) => *n != 0,
            Value::Str(s) => !s.is_empty(),
            Value::List(l) => !l.is_empty(),
            Value::Dict(d) => !d.is_empty(),
        }
    }
    fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Dict(d) => d.iter().find(|(k, _)| k.iter().copied().eq(key.chars())).map(|(_, v)| v),
            _ => None,
        }
    }
}

// ---- SHA-256 (std only) ----
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
        0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
        0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
        0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

fn sha_of(t: &[char]) -> Vec<char> {
    sha256_hex(t.iter().collect::<String>().as_bytes()).chars().collect()
}

/// Python slice `t[start:end]` on code points.
fn slice(t: &[char], start: isize, end: isize) -> &[char] {
    let n = t.len() as isize;
    let fix = |v: isize| -> isize { if v < 0 { (v + n).max(0) } else { v.min(n) } };
    let (s, e) = (fix(start), fix(end));
    if s < e { &t[s as usize..e as usize] } else { &[] }
}

fn strip_ends_with_semicolon(t: &[char]) -> bool {
    let mut e = t.len();
    while e > 0 && py_isspace(t[e - 1]) {
        e -= 1;
    }
    e > 0 && t[e - 1] == ';'
}

/// `rank(flow, phase, donors, evidence, source, header)`. `None` (left to the Python): the Python raises or reads a
/// shape this port does not model (an empty or out-of-range `phase`, evidence entries that are not dicts, a
/// `source_lines` that is not a list).
pub fn rank(clean: &[char], nodes: &[Node], phase: &[isize], donors: &[Vec<char>], evidence: &Value, source: &[char], header: &[char]) -> Option<Vec<Vec<char>>> {
    if rx(&[&cs(r"^\s*#\s*(?:line\b|\d)")], MULTILINE).search(source, 0).is_some() {
        return Some(donors.to_vec());
    }
    let none = Value::Dict(vec![]);
    let ev = if evidence.truthy() { evidence } else { &none };
    if !matches!(ev, Value::Dict(_)) {
        return None;
    }
    let pick = |v: Option<&Value>| -> Value { match v { Some(x) if x.truthy() => x.clone(), _ => Value::Dict(vec![]) } };
    let (trace, allocation) = (pick(ev.get("value_trace")), pick(ev.get("allocation")));
    if !matches!(trace, Value::Dict(_)) || !matches!(allocation, Value::Dict(_)) {
        return None;
    }
    let truthy = |v: &Value, k: &str| v.get(k).map_or(false, |x| x.truthy());
    let hash_is = |v: &Value, k: &str, t: &[char]| matches!(v.get(k), Some(Value::Str(s)) if *s == sha_of(t));
    if truthy(&trace, "truncated") || truthy(&allocation, "truncated") || !hash_is(&trace, "source_sha256", source) || !hash_is(&trace, "header_sha256", header) {
        return Some(donors.to_vec());
    }
    let values = match allocation.get("values") {
        Some(v) if v.truthy() => Some(v),
        _ => trace.get("values"),
    };
    let values: Vec<Value> = match values {
        None => vec![],
        Some(Value::List(l)) => l.clone(),
        Some(_) => return Some(donors.to_vec()),
    };
    let idx = |n: isize| -> Option<usize> { if n < 0 || n as usize >= nodes.len() { None } else { Some(n as usize) } };
    let mut last: Option<isize> = None;
    for &n in phase {
        let e = nodes[idx(n)?].end;
        last = Some(last.map_or(e, |l| l.max(e)));
    }
    let last = last?;
    let mut calls: i128 = 0;
    for &n in phase {
        let node = &nodes[idx(n)?];
        let text = slice(clean, node.start, node.end);
        if text.contains(&'(') && strip_ends_with_semicolon(text) {
            calls += 1;
        }
    }
    let mut definitions: Vec<(usize, Vec<&Node>)> = vec![];
    for node in nodes {
        if !node.defines.is_empty() {
            let line = slice(source, 0, node.start).iter().filter(|&&c| c == '\n').count() + 1;
            match definitions.iter_mut().find(|(l, _)| *l == line) {
                Some((_, v)) => v.push(node),
                None => definitions.push((line, vec![node])),
            }
        }
    }
    let mut scored: Vec<(&Vec<char>, (i128, i128))> = vec![];
    for name in donors {
        let mut scores = vec![];
        for (line, ns) in &definitions {
            if ns.len() != 1 || ns[0].start < last {
                continue;
            }
            let mut uniq: Vec<&Vec<char>> = vec![];
            for d in &ns[0].defines {
                if !uniq.contains(&d) {
                    uniq.push(d);
                }
            }
            if uniq.len() != 1 || uniq[0] != name {
                continue;
            }
            let mut matching = vec![];
            for v in &values {
                if !matches!(v, Value::Dict(_)) {
                    continue;
                }
                let found = match v.get("source_lines") {
                    None => false,
                    Some(Value::List(l)) => l.iter().any(|x| match x {
                        Value::Int(n) => *n == *line as i128,
                        Value::Bool(b) => (*b as i128) == *line as i128,
                        _ => false,
                    }),
                    Some(_) => return None,
                };
                if found {
                    matching.push(v);
                }
            }
            if matching.len() != 1 {
                continue;
            }
            let value = matching[0];
            let crossed = match value.get("calls_crossed") {
                Some(Value::Int(n)) if *n >= 0 => *n,
                _ => continue,
            };
            let order = match value.get("allocation_rank") {
                Some(Value::Int(n)) if *n >= 0 => *n,
                _ => 1000000,
            };
            scores.push(((crossed - calls).abs(), order));
        }
        if scores.len() == 1 {
            if let Some(e) = scored.iter_mut().find(|(n, _)| *n == name) {
                e.1 = scores[0];
            } else {
                scored.push((name, scores[0]));
            }
        }
    }
    let mut keyed: Vec<((bool, (i128, i128)), &Vec<char>)> = donors
        .iter()
        .map(|n| match scored.iter().find(|(s, _)| *s == n) {
            Some((_, sc)) => ((false, *sc), n),
            None => ((true, (1000000, 1000000)), n),
        })
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    Some(keyed.into_iter().map(|(_, n)| n.clone()).collect())
}

fn tree(a: &str) -> Value {
    use super::fmt::*;
    if a == "none" {
        return Value::Null;
    }
    let f = items(a);
    match String::from_utf8(text(f[0]).iter().map(|&c| c as u8).collect()).unwrap().as_str() {
        "n" => Value::Null,
        "b" => Value::Bool(f[1] == "1"),
        "i" => Value::Int(f[1].parse().unwrap()),
        "s" => Value::Str(text(f[1])),
        "l" => Value::List(items(f[1]).iter().map(|x| tree(x)).collect()),
        _ => Value::Dict(items(f[1]).iter().map(|kv| {
            let p = items(kv);
            (text(p[0]), tree(p[1]))
        }).collect()),
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "lifetime_donor_ranking.rank" => {
            // flow = [clean, [nodes]] as in later_local_phases; evidence = None or [tree] (a tagged value tree)
            let flow = items(a[0]);
            let clean = text(flow[0]);
            let nodes: Vec<Node> = items(flow[1])
                .iter()
                .map(|n| {
                    let f = items(n);
                    Node {
                        start: int(f[0]),
                        end: int(f[1]),
                        successors: items(f[2]).iter().map(|x| int(x)).collect(),
                        defines: items(f[3]).iter().map(|x| text(x)).collect(),
                        live: items(f[4]).iter().map(|x| text(x)).collect(),
                    }
                })
                .collect();
            let phase: Vec<isize> = items(a[1]).iter().map(|x| int(x)).collect();
            let donors: Vec<Vec<char>> = items(a[2]).iter().map(|x| text(x)).collect();
            let evidence = if a[3] == "none" { Value::Null } else { tree(items(a[3])[0]) };
            let r = rank(&clean, &nodes, &phase, &donors, &evidence, &text(a[4]), &text(a[5]));
            Some(r.map_or("ni".into(), |v| list(&v, |n| s(n))))
        }
        _ => None,
    }
}
