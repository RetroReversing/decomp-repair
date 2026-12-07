//! mips_arguments.py: conservative register-position evidence for ordinary MIPS integer argument repairs.
use std::collections::BTreeSet;

fn immediate(op: u32) -> bool {
    matches!(op, 8..=14 | 32 | 33 | 35 | 36 | 37 | 40 | 41 | 43)
}
fn is_arg(r: u32) -> bool {
    (4..8).contains(&r)
}

/// `evidence(candidate, target, relocated, big)`: `(kind, delta, registers)`, or `None`.
pub fn evidence(candidate: &[u8], target: &[u8], relocated: &[i64], big: bool) -> Option<(&'static str, i64, BTreeSet<i64>)> {
    if candidate.is_empty() || candidate.len() != target.len() || candidate.len() % 4 != 0 {
        return None;
    }
    let word = |b: &[u8]| -> Vec<u32> {
        b.chunks(4).map(|c| if big { u32::from_be_bytes([c[0], c[1], c[2], c[3]]) } else { u32::from_le_bytes([c[0], c[1], c[2], c[3]]) }).collect()
    };
    let left = word(candidate);
    let right = word(target);
    let calls: Vec<usize> = left.iter().enumerate().filter(|(_, &w)| matches!(w >> 26, 2 | 3)).map(|(i, _)| i).collect();
    let mut differences: Vec<(&'static str, i64, i64)> = vec![];
    for (i, (&x, &y)) in left.iter().zip(right.iter()).enumerate() {
        if x == y {
            continue;
        }
        if relocated.contains(&(i as i64 * 4)) {
            if x >> 26 != y >> 26 {
                return None;
            }
            continue;
        }
        let op = x >> 26;
        let funct = x & 63;
        let mut kind: Option<&'static str> = None;
        let (mut old, mut new) = (None::<u32>, None::<u32>);
        if immediate(op) && x & !0x1f0000 == y & !0x1f0000 && !matches!(op, 40 | 41 | 43) {
            old = Some(x >> 16 & 31);
            new = Some(y >> 16 & 31);
            kind = Some("outgoing");
        } else if op == 0 && (funct == 0x21 || funct == 0x25) && x & !0xf800 == y & !0xf800 {
            old = Some(x >> 11 & 31);
            new = Some(y >> 11 & 31);
            kind = Some("outgoing");
        } else if immediate(op) && x & !0x3e00000 == y & !0x3e00000 {
            old = Some(x >> 21 & 31);
            new = Some(y >> 21 & 31);
            kind = Some("incoming");
        } else if op == 0 && (funct == 0x21 || funct == 0x25) && (x >> 16 & 31) == 0 && x & !0x3e00000 == y & !0x3e00000 {
            old = Some(x >> 21 & 31);
            new = Some(y >> 21 & 31);
            kind = Some("incoming");
        } else if op == 0 && (funct == 0x21 || funct == 0x25) && (x >> 21 & 31) == 0 && x & !0x1f0000 == y & !0x1f0000 {
            old = Some(x >> 16 & 31);
            new = Some(y >> 16 & 31);
            kind = Some("incoming");
        }
        let (Some(old), Some(new)) = (old, new) else { return None };
        if !is_arg(old) || !is_arg(new) || new <= old {
            return None;
        }
        if kind == Some("incoming") {
            for &w in &left[..i] {
                let opcode = w >> 26;
                if (1..=7).contains(&opcode) || opcode == 0 && matches!(w & 63, 8 | 9) {
                    return None;
                }
                let known = matches!(opcode, 0 | 15 | 49 | 53 | 57 | 61) || immediate(opcode);
                if !known || opcode == 0 && matches!(w & 63, 12 | 13) {
                    return None;
                }
                let dest = if opcode == 0 {
                    Some(w >> 11 & 31)
                } else if (immediate(opcode) && !matches!(opcode, 40 | 41 | 43)) || opcode == 15 {
                    Some(w >> 16 & 31)
                } else {
                    None
                };
                if dest == Some(old) || dest == Some(new) {
                    return None;
                }
            }
        } else {
            if left.len() > 64 || calls.len() != 1 || !(calls[0] as i64 - 8 <= i as i64 && i <= calls[0] + 1) {
                return None;
            }
            if left.iter().any(|&w| matches!(w >> 26, 1 | 4 | 5 | 6 | 7)) {
                return None;
            }
        }
        differences.push((kind.unwrap(), new as i64 - old as i64, old as i64 - 4));
    }
    if differences.is_empty() || differences.len() > 4 {
        return None;
    }
    let first = (differences[0].0, differences[0].1);
    if differences.iter().any(|d| (d.0, d.1) != first) {
        return None;
    }
    Some((first.0, first.1, differences.iter().map(|d| d.2).collect()))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let bytes = |x: &str| -> Vec<u8> { items(x).iter().map(|v| v.parse::<u8>().unwrap()).collect() };
    match name {
        "mips_arguments.evidence" => {
            let rel: Vec<i64> = items(a[2]).iter().map(|v| v.parse().unwrap()).collect();
            Some(opt(evidence(&bytes(a[0]), &bytes(a[1]), &rel, boolean(a[3])), |(k, d, r)| {
                tuple(&[s(&k.chars().collect::<Vec<_>>()), d.to_string(), wire_set(&r.into_iter().collect::<Vec<_>>(), |x| x.to_string())])
            }))
        }
        _ => None,
    }
}
