//! mips_addresses.py: conservative absolute addresses from raw MIPS words, never pretty relocation labels.
use super::{cs, rx};
use std::collections::{BTreeMap, BTreeSet, HashMap};

fn is_memory(op: u32) -> bool {
    matches!(op, 32 | 33 | 35 | 36 | 37 | 39 | 40 | 41 | 43 | 49 | 53 | 55 | 57 | 61 | 63)
}

/// `resolved(code, big=True)`: offset -> absolute effective address, in offset order.
pub fn resolved(code: &[u8], big: bool) -> Vec<(usize, i64)> {
    if code.len() % 4 != 0 {
        return vec![];
    }
    let mut registers: HashMap<u32, i64> = HashMap::new();
    let mut result = vec![];
    for offset in (0..code.len()).step_by(4) {
        let c = &code[offset..offset + 4];
        let word = if big { u32::from_be_bytes([c[0], c[1], c[2], c[3]]) } else { u32::from_le_bytes([c[0], c[1], c[2], c[3]]) };
        let (op, rs, rt, imm) = (word >> 26, (word >> 21) & 31, (word >> 16) & 31, word & 65535);
        let signed = if imm < 32768 { imm as i64 } else { imm as i64 - 65536 };
        if op == 15 {
            if rt != 0 {
                registers.insert(rt, (imm as i64) << 16);
            }
            continue;
        }
        if is_memory(op) || op == 9 || op == 13 {
            let mut value = None;
            if let Some(&r) = registers.get(&rs) {
                let v = (if op == 13 { r | imm as i64 } else { r + signed }) & 0xffffffff;
                value = Some(v);
                result.push((offset, v));
            }
            if op == 9 || op == 13 {
                registers.remove(&rt);
                if rt != 0 {
                    if let Some(v) = value {
                        registers.insert(rt, v);
                    }
                }
            } else if matches!(op, 32 | 33 | 35 | 36 | 37 | 39 | 55) {
                registers.remove(&rt);
            }
            continue;
        }
        if op == 0 {
            if matches!(word & 63, 8 | 9 | 12 | 13) {
                registers.clear();
            } else if word != 0 {
                registers.remove(&((word >> 11) & 31));
            }
        } else {
            registers.clear();
        }
    }
    result
}

/// `addresses(asm)`. `None`: an address field longer than the port reads exactly.
pub fn addresses(asm: &[char]) -> Option<BTreeSet<i64>> {
    let re = rx(&[&cs(r"/\*\s*[0-9A-Fa-f]+\s+([0-9A-Fa-f]+)\s+([0-9A-Fa-f]{8})\s*\*/")], 0);
    let mut result = BTreeSet::new();
    let mut chunk: Vec<u8> = vec![];
    let mut previous: Option<u128> = None;
    let grp = |m: &[Option<usize>], n: usize| -> String { asm[m[2 * n].unwrap()..m[2 * n + 1].unwrap()].iter().collect() };
    for m in re.find_all(asm) {
        let address = grp(&m, 1);
        let word = grp(&m, 2);
        if address.len() > 30 {
            return None;
        }
        let pc = u128::from_str_radix(&address, 16).unwrap();
        if let Some(p) = previous {
            if pc != p + 4 {
                result.extend(resolved(&chunk, true).into_iter().map(|x| x.1));
                chunk.clear();
            }
        }
        for k in 0..4 {
            chunk.push(u8::from_str_radix(&word[2 * k..2 * k + 2], 16).unwrap());
        }
        previous = Some(pc);
    }
    result.extend(resolved(&chunk, true).into_iter().map(|x| x.1));
    Some(result)
}

/// `aligned(rows, target, candidate, big=True)`: `(row, target address, candidate address)` per row that has one.
/// `None`: a row that is not three strings (Python raises).
pub fn aligned(rows: &[Vec<Vec<char>>], target: &[u8], candidate: &[u8], big: bool) -> Option<Vec<(usize, Option<i64>, Option<i64>)>> {
    if rows.iter().any(|r| r.len() != 3) {
        return None;
    }
    if target.len() != 4 * rows.iter().filter(|r| !r[1].is_empty()).count() || candidate.len() != 4 * rows.iter().filter(|r| !r[2].is_empty()).count() {
        return Some(vec![]);
    }
    let wanted: BTreeMap<usize, i64> = resolved(target, big).into_iter().collect();
    let actual: BTreeMap<usize, i64> = resolved(candidate, big).into_iter().collect();
    let (mut ti, mut ci) = (0usize, 0usize);
    let mut result = vec![];
    for (index, r) in rows.iter().enumerate() {
        let (left, right) = (!r[1].is_empty(), !r[2].is_empty());
        let a = if left { wanted.get(&ti).copied() } else { None };
        let b = if right { actual.get(&ci).copied() } else { None };
        if a.is_some() || b.is_some() {
            result.push((index, a, b));
        }
        ti += 4 * left as usize;
        ci += 4 * right as usize;
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let bytes = |x: &str| -> Vec<u8> { items(x).iter().map(|v| v.parse::<u8>().unwrap()).collect() };
    match name {
        "mips_addresses.resolved" => {
            let r = resolved(&bytes(a[0]), boolean(a[1]));
            Some(list(&r, |(o, v)| format!("[{o},{v}]")))
        }
        "mips_addresses.addresses" => {
            let asm = if a[0] == "none" { vec![] } else { text(a[0]) };
            Some(addresses(&asm).map_or("ni".into(), |r| wire_set(&r.into_iter().collect::<Vec<_>>(), |x| x.to_string())))
        }
        "mips_addresses.aligned" => {
            let rows: Vec<Vec<Vec<char>>> = items(a[0]).iter().map(|r| items(r).iter().map(|c| text(c)).collect()).collect();
            Some(match aligned(&rows, &bytes(a[1]), &bytes(a[2]), boolean(a[3])) {
                None => "ni".into(),
                Some(r) => list(&r, |(i, t, c)| {
                    let o = |v: &Option<i64>| v.map_or("none".to_string(), |x| x.to_string());
                    format!("[[{},{}],[{},{}],[{},{}]]", s(&cs("row")), i, s(&cs("target")), o(t), s(&cs("candidate")), o(c))
                }),
            })
        }
        _ => None,
    }
}
