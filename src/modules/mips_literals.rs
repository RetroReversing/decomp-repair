//! mips_literals.py: small aligned MIPS constant differences that can guide a bounded C repair.

const IMMEDIATE: [u32; 15] = [8, 9, 10, 11, 12, 13, 14, 32, 33, 35, 36, 37, 40, 41, 43];
const UNSIGNED: [u32; 3] = [12, 13, 14];

/// `changes(left, right, relocated, big)`: `(kind, old, new, count)` rows in the Counter's insertion order.
pub fn changes(left: &[u8], right: &[u8], relocated: &[i128], big: bool) -> Vec<(&'static str, u32, u32, i64)> {
    if left.is_empty() || left.len() != right.len() || left.len() % 4 != 0 {
        return vec![];
    }
    let word = |t: &[u8], o: usize| -> u32 {
        let a = [t[o], t[o + 1], t[o + 2], t[o + 3]];
        if big { u32::from_be_bytes(a) } else { u32::from_le_bytes(a) }
    };
    let mut evidence: Vec<((&'static str, u32, u32), i64)> = vec![];
    let mut bump = |key: (&'static str, u32, u32), ev: &mut Vec<((&'static str, u32, u32), i64)>| {
        match ev.iter_mut().find(|(k, _)| *k == key) {
            Some((_, n)) => *n += 1,
            None => ev.push((key, 1)),
        }
    };
    for offset in (0..left.len()).step_by(4) {
        let (x, y) = (word(left, offset), word(right, offset));
        if x == y || relocated.contains(&(offset as i128)) {
            continue;
        }
        let op = x >> 26;
        if IMMEDIATE.contains(&op) && x >> 16 == y >> 16 {
            let (old, new) = (x & 65535, y & 65535);
            if !UNSIGNED.contains(&op) && old.max(new) >= 32768 {
                return vec![];
            }
            bump(("literal", old, new), &mut evidence);
        } else if op == 0 && [0, 2, 3].contains(&(x & 63)) && (x >> 21) & 31 == 0 && x & !0x7c0 == y & !0x7c0 {
            bump((if x & 63 == 0 { "left" } else { "right" }, (x >> 6) & 31, (y >> 6) & 31), &mut evidence);
        } else {
            return vec![];
        }
    }
    let mut seen: Vec<((&str, u32), u32)> = vec![];
    for ((kind, old, new), _) in &evidence {
        match seen.iter().find(|(k, _)| *k == (*kind, *old)) {
            Some((_, n)) if n != new => return vec![],
            Some(_) => {}
            None => seen.push(((*kind, *old), *new)),
        }
    }
    if evidence.len() <= 2 {
        evidence.into_iter().map(|((k, o, n), c)| (k, o, n, c)).collect()
    } else {
        vec![]
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        // bytes arrive as lists of byte values
        "mips_literals.changes" => {
            let bytes = |x: &str| -> Vec<u8> { items(x).iter().map(|v| int(v) as u8).collect() };
            let relocated: Vec<i128> = items(a[2]).iter().map(|v| int(v) as i128).collect();
            let rows = changes(&bytes(a[0]), &bytes(a[1]), &relocated, boolean(a[3]));
            Some(list(&rows, |(k, o, n, c)| tuple(&[s(&k.chars().collect::<Vec<_>>()), o.to_string(), n.to_string(), c.to_string()])))
        }
        _ => None,
    }
}
