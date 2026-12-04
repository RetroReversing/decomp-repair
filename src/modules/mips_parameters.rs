//! mips_parameters.py: aligned MIPS evidence for one threshold/subtraction/signed-divisor parameter change.
use super::mips_templates::Json;
use std::collections::BTreeSet;

/// One function as `scale_changes` reads it: `target`, `relocs` (JSON text) and `vram`.
pub struct Fn<'a> {
    pub target: Option<&'a [u8]>,
    pub relocs: Option<&'a [char]>,
    pub vram: Option<i128>,
}

/// Offsets of the relocation rows with at least three fields, divided by four (floor). `None`: Python raises or reads
/// the JSON in a way this port does not (floats, non-list rows).
fn relocated_words(f: &Fn) -> Option<Vec<i128>> {
    let text: Vec<char> = match f.relocs {
        Some(r) if !r.is_empty() => r.to_vec(),
        _ => "[]".chars().collect(),
    };
    let Json::List(rows) = super::mips_templates::parse_json(&text)? else { return None };
    let mut out = vec![];
    for row in rows {
        let Json::List(row) = row else { return None };
        if row.len() >= 3 {
            let Json::Int(o) = row[0] else { return None };
            out.push(o.div_euclid(4));
        }
    }
    Some(out)
}

fn shifts_for(m: i128, n: i128) -> Vec<i128> {
    (0..31).filter(|&s| m < 0x80000000 && m == ((1i128 << (32 + s)) + n - 1).div_euclid(n)).collect()
}

/// `scale_changes(a, b, big)`: the `(old, new)` thresholds. `None`: see `relocated_words`.
pub fn scale_changes(a: &Fn, b: &Fn, big: bool) -> Option<Vec<(u32, u32)>> {
    let left = a.target.unwrap_or(&[]);
    let right = b.target.unwrap_or(&[]);
    if left.is_empty() || left.len() != right.len() || left.len() % 4 != 0 {
        return Some(vec![]);
    }
    let word = |b: &[u8]| -> Vec<u32> {
        b.chunks(4).map(|c| if big { u32::from_be_bytes([c[0], c[1], c[2], c[3]]) } else { u32::from_le_bytes([c[0], c[1], c[2], c[3]]) }).collect()
    };
    let xs = word(left);
    let ys = word(right);
    let mut relocated: BTreeSet<i128> = BTreeSet::new();
    for f in [a, b] {
        relocated.extend(relocated_words(f)?);
    }
    let rel = |i: usize| relocated.contains(&(i as i128));
    let mut thresholds: BTreeSet<(u32, u32)> = BTreeSet::new();
    for (i, (&x, &y)) in xs.iter().zip(ys.iter()).enumerate() {
        if !rel(i) && x != y && x >> 16 == y >> 16 && x >> 26 == 10 && (2..32768).contains(&(x & 65535)) && (2..32768).contains(&(y & 65535)) {
            thresholds.insert((x & 65535, y & 65535));
        }
    }
    let mut result = vec![];
    for &(old, new) in thresholds.iter().take(4) {
        let mut allowed: BTreeSet<usize> = BTreeSet::new();
        let (mut negative, mut reciprocal) = (false, false);
        let mut shifts: BTreeSet<(i128, i128)> = BTreeSet::new();
        for (i, (&x, &y)) in xs.iter().zip(ys.iter()).enumerate() {
            if x >> 26 != 15 || x >> 16 != y >> 16 {
                continue;
            }
            let reg = x >> 16 & 31;
            for j in i + 1..(i + 9).min(xs.len()) {
                let (u, v) = (xs[j], ys[j]);
                if u >> 26 != 13 || u >> 16 != v >> 16 || u >> 21 & 31 != reg || u >> 16 & 31 != reg {
                    continue;
                }
                let m = (((x & 65535) as i128) << 16) | (u & 65535) as i128;
                let n = (((y & 65535) as i128) << 16) | (v & 65535) as i128;
                let (os, ns) = (shifts_for(m, old as i128), shifts_for(n, new as i128));
                let pairs: Vec<(i128, i128)> = os.iter().flat_map(|&s| ns.iter().map(move |&t| (s, t))).collect();
                if pairs.len() == 1 && !(rel(i) || rel(j)) {
                    allowed.insert(i);
                    allowed.insert(j);
                    shifts.insert(pairs[0]);
                    reciprocal = true;
                }
            }
        }
        let mut broke = false;
        for (i, (&x, &y)) in xs.iter().zip(ys.iter()).enumerate() {
            if x == y || rel(i) || allowed.contains(&i) {
                continue;
            }
            if x >> 16 == y >> 16 && (x >> 26 == 9 || x >> 26 == 10) {
                let pair = (x & 65535, y & 65535);
                if x >> 26 == 10 && pair == (old, new) {
                    allowed.insert(i);
                    continue;
                }
                if x >> 26 == 9 && pair == (old.wrapping_neg() & 65535, new.wrapping_neg() & 65535) {
                    negative = true;
                    allowed.insert(i);
                    continue;
                }
            }
            if x & !0x7c0 == y & !0x7c0 && x >> 26 == 0 && x & 63 == 3 && shifts.contains(&(((x >> 6) & 31) as i128, ((y >> 6) & 31) as i128)) {
                allowed.insert(i);
                continue;
            }
            if x >> 26 == y >> 26 && y >> 26 == 2 {
                if let (Some(av), Some(bv)) = (a.vram, b.vram) {
                    let xa = ((av + i as i128 * 4 + 4) & 0xf0000000) | (((x & 0x3ffffff) as i128) << 2);
                    let ya = ((bv + i as i128 * 4 + 4) & 0xf0000000) | (((y & 0x3ffffff) as i128) << 2);
                    let p = xa - av;
                    if 0 <= p && p == ya - bv && p < left.len() as i128 {
                        allowed.insert(i);
                        continue;
                    }
                }
            }
            broke = true;
            break;
        }
        if !broke && negative && reciprocal {
            result.push((old, new));
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let parse = |x: &str| -> (Option<Vec<u8>>, Option<Vec<char>>, Option<i128>) {
        let (mut t, mut r, mut v) = (None, None, None);
        for pair in items(x) {
            let kv = items(pair);
            let key: String = text(kv[0]).iter().collect();
            match key.as_str() {
                "target" if kv[1] != "none" => t = Some(items(kv[1]).iter().map(|q| q.parse::<u8>().unwrap()).collect()),
                "relocs" if kv[1] != "none" => r = Some(text(kv[1])),
                "vram" if kv[1] != "none" => v = Some(int(kv[1]) as i128),
                _ => {}
            }
        }
        (t, r, v)
    };
    match name {
        "mips_parameters.scale_changes" => {
            let (at, ar, av) = parse(a[0]);
            let (bt, br, bv) = parse(a[1]);
            let fa = Fn { target: at.as_deref(), relocs: ar.as_deref(), vram: av };
            let fb = Fn { target: bt.as_deref(), relocs: br.as_deref(), vram: bv };
            Some(match scale_changes(&fa, &fb, boolean(a[2])) {
                None => "ni".into(),
                Some(r) => list(&r, |(o, n)| tuple(&[o.to_string(), n.to_string()])),
            })
        }
        _ => None,
    }
}
