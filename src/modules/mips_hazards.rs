//! mips_hazards.py: advisory one-word branch-label movement around a NOP.
use super::{cs, rx};
use crate::scan::py_isspace;

fn strip(t: &[char]) -> &[char] {
    let mut s = 0;
    let mut e = t.len();
    while s < e && py_isspace(t[s]) {
        s += 1;
    }
    while e > s && py_isspace(t[e - 1]) {
        e -= 1;
    }
    &t[s..e]
}

/// `re.sub(r'\s+', '', s)`.
fn normalize(t: &[char]) -> Vec<char> {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

const BRANCHES: [&str; 12] = ["b", "j", "beq", "bne", "beqz", "bnez", "bgez", "bgtz", "blez", "bltz", "bc1t", "bc1f"];

/// `rows_witness(rows)`; `rows` is `None` when any row is not a list/tuple of three strings (Python answers False then).
/// `None` (left to the Python): a branch offset beyond 128 bits.
pub fn rows_witness(rows: Option<&[[Vec<char>; 3]]>) -> Option<bool> {
    let rows = match rows {
        Some(r) if !r.is_empty() => r,
        _ => return Some(false),
    };
    let changed: Vec<(&Vec<char>, &Vec<char>)> = rows.iter().filter(|r| r[0] != [' ']).map(|r| (&r[1], &r[2])).collect();
    let nop: Vec<char> = "nop".chars().collect();
    if !(1..=8).contains(&changed.len()) || !rows.iter().any(|r| strip(&r[1]) == &nop[..] || strip(&r[2]) == &nop[..]) {
        return Some(false);
    }
    let mut branches = 0;
    let (mut left, mut right): (Vec<Vec<char>>, Vec<Vec<char>>) = (vec![], vec![]);
    let pat = rx(
        &[&cs(r"(?:(.+?\s+)(0x[0-9a-fA-F]+|[A-Za-z_]\w*\+0x[0-9a-fA-F]+|\.L[0-9a-fA-F]+)$)\Z")],
        0,
    );
    for (a, bb) in changed {
        let (sa, sb) = (strip(a), strip(bb));
        let x = pat.match_at(sa, 0);
        let y = pat.match_at(sb, 0);
        let mut done = false;
        if let (Some(x), Some(y)) = (&x, &y) {
            let g = |t: &[char], c: &Vec<Option<usize>>, n: usize| -> Vec<char> { t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()].to_vec() };
            let (x1, x2, y1, y2) = (g(sa, x, 1), g(sa, x, 2), g(sb, y, 1), g(sb, y, 2));
            let first: String = strip(&x1).iter().collect::<String>().split(|c: char| py_isspace(c)).next().unwrap_or("").to_string();
            if BRANCHES.contains(&first.as_str()) {
                let dot_l: Vec<char> = ".L".chars().collect();
                let prefix = |v: &[char]| -> Vec<char> {
                    if v.starts_with(&dot_l) {
                        dot_l.clone()
                    } else {
                        let s: String = v.iter().collect();
                        s.rsplitn(2, "0x").nth(1).unwrap_or("").chars().collect()
                    }
                };
                let value = |v: &[char]| -> Option<i128> {
                    let s: String = v.iter().collect();
                    let digits = if v.starts_with(&dot_l) { s[2..].to_string() } else { s.rsplitn(2, "0x").next().unwrap().to_string() };
                    i128::from_str_radix(&digits, 16).ok()
                };
                if normalize(&x1) != normalize(&y1) || prefix(&x2) != prefix(&y2) {
                    return Some(false);
                }
                let (vx, vy) = (value(&x2)?, value(&y2)?);
                if (vx - vy).abs() != 4 {
                    return Some(false);
                }
                branches += 1;
                let label: Vec<char> = "LABEL".chars().collect();
                left.push([normalize(&x1), label.clone()].concat());
                right.push([normalize(&y1), label].concat());
                done = true;
            }
        }
        if !done {
            left.push(normalize(a));
            right.push(normalize(bb));
        }
    }
    if branches == 0 {
        return Some(false);
    }
    left.retain(|v| !v.is_empty());
    right.retain(|v| !v.is_empty());
    left.sort();
    right.sort();
    Some(left == right)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_hazards.rows_witness" => {
            if !a[0].starts_with('[') {
                return Some(b(false));
            }
            let mut rows: Vec<[Vec<char>; 3]> = vec![];
            for r in items(a[0]) {
                if !r.starts_with('[') {
                    return Some(b(false));
                }
                let p = items(r);
                if p.len() != 3 || p.iter().any(|x| *x == "none" || x.starts_with('[')) {
                    return Some(b(false));
                }
                rows.push([text(p[0]), text(p[1]), text(p[2])]);
            }
            Some(rows_witness(Some(&rows)).map_or("ni".into(), b))
        }
        _ => None,
    }
}
