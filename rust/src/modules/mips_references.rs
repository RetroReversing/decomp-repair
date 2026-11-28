//! mips_references.py: direct edges and locally materialized addresses in frozen scalar-MIPS code.
use super::mips::mips_uses;
use std::collections::{HashMap, HashSet};

fn is_branch_op(op: i64) -> bool {
    matches!(op, 1 | 4 | 5 | 6 | 7 | 20 | 21 | 22 | 23)
}

/// `list(references(image, start, end, vram, big_endian=...))`: (target, instruction offset, kind).
/// `None` (keep the Python) for a range that is not inside the image or a negative start: the Python then reads short
/// slices and negative indexes.
pub fn references(image: &[u8], start: i64, end: i64, vram: i64, big_endian: bool) -> Option<Vec<(i64, i64, &'static str)>> {
    if start < 0 || end > image.len() as i64 {
        return None;
    }
    let word = |at: i64| -> i64 {
        let b = &image[at as usize..at as usize + 4];
        let a = [b[0], b[1], b[2], b[3]];
        (if big_endian { u32::from_be_bytes(a) } else { u32::from_le_bytes(a) }) as i64
    };
    let mut uppers: HashMap<i64, (i64, i64)> = HashMap::new();
    let mut delay = false;
    let mut joins: HashSet<i64> = HashSet::new();
    let mut out = vec![];
    let mut at = start;
    while at < end - 3 {
        let w = word(at);
        let op = w >> 26;
        let pc = vram + at - start;
        if is_branch_op(op) || (op == 17 && (w >> 21) & 31 == 8) {
            joins.insert(at + 4 + (((w & 0xffff) ^ 0x8000) - 0x8000) * 4);
        } else if op == 2 || op == 3 {
            let target = ((pc + 4) & 0xf0000000) | ((w & 0x3ffffff) << 2);
            joins.insert(start + target - vram);
        }
        at += 4;
    }
    let mut at = start;
    while at < end - 3 {
        let w = word(at);
        let op = w >> 26;
        let rs = (w >> 21) & 31;
        let rt = (w >> 16) & 31;
        let pc = vram + at - start;
        if joins.contains(&at) {
            uppers.clear();
        }
        let upper = uppers.get(&rs).copied();
        match mips_uses(w, "") {
            None => uppers.clear(),
            Some((_, written)) => {
                for r in 0..64 {
                    if written >> r & 1 == 1 {
                        uppers.remove(&r);
                    }
                }
            }
        }
        if op == 15 && rt != 0 {
            uppers.insert(rt, ((w & 0xffff) << 16, at));
        } else if op == 9 || op == 13 {
            if let Some(u) = upper {
                if at - u.1 <= 32 {
                    let imm = ((w & 0xffff) ^ 0x8000) - 0x8000;
                    let target = (if op == 9 { u.0 + imm } else { u.0 | (w & 0xffff) }) & 0xffffffff;
                    out.push((target, at, "address"));
                }
            }
        }
        if op == 2 || op == 3 {
            out.push((((pc + 4) & 0xf0000000) | ((w & 0x3ffffff) << 2), at, if op == 3 { "call" } else { "branch" }));
        } else if is_branch_op(op) || (op == 17 && rs == 8) {
            let imm = ((w & 0xffff) ^ 0x8000) - 0x8000;
            out.push((pc + 4 + imm * 4, at, "branch"));
        }
        if delay {
            uppers.clear();
            delay = false;
        }
        if matches!(op, 1..=7 | 20..=23) || (op == 17 && rs == 8) || (op == 0 && matches!(w & 63, 8 | 9)) {
            delay = true;
        }
        at += 4;
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_references.references" => {
            let image: Vec<u8> = items(a[0]).iter().map(|x| x.parse::<u8>().unwrap()).collect();
            Some(match references(&image, int(a[1]) as i64, int(a[2]) as i64, int(a[3]) as i64, boolean(a[4])) {
                None => "ni".into(),
                Some(v) => list(&v, |(t, at, k)| tuple(&[t.to_string(), at.to_string(), s(&cs(k))])),
            })
        }
        _ => None,
    }
}
use super::cs;
