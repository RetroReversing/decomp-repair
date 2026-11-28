//! mips_pointer_lifetime.py: narrow saved-field evidence across a call.
use super::{cs, escape, rx};
use crate::scan::py_isspace;

const REG: &str = r"\$\w+";
const NUM: &str = r"(?:0x[0-9a-fA-F]+|\d+)";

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

/// `str.splitlines()`.
fn splitlines(t: &[char]) -> Vec<Vec<char>> {
    let mut out = vec![];
    let mut cur = vec![];
    let mut i = 0;
    while i < t.len() {
        let c = t[i];
        if "\n\r\x0b\x0c\x1c\x1d\x1e\u{85}\u{2028}\u{2029}".contains(c) {
            if c == '\r' && t.get(i + 1) == Some(&'\n') {
                i += 1;
            }
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
        i += 1;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `re.fullmatch(pattern, text)`: a match from 0 that ends at `\Z`.
fn full(parts: &[&[char]], text: &[char]) -> Option<Vec<Option<usize>>> {
    let head = cs("(?:");
    let mut p = vec![&head[..]];
    p.extend_from_slice(parts);
    let tail = cs(r")\Z");
    p.push(&tail);
    rx(&p, 0).match_at(text, 0)
}

fn group(t: &[char], c: &[Option<usize>], n: usize) -> Vec<char> {
    t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()].to_vec()
}

/// `int(text, 0)` for `0x..` or decimal digits; `None` where the Python raises or reads in its own way (leading zeros,
/// non-ASCII digits, more than 128 bits).
fn int0(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    if !s.is_ascii() {
        return None;
    }
    if let Some(h) = s.strip_prefix("0x") {
        return i128::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') && s.bytes().any(|c| c != b'0') {
        return None;
    }
    s.parse().ok()
}

/// `read(asm)`: `(offset, callee, ordinal)` for up to two saved fields. `None`: the Python raises or reads the number in
/// its own way (see `int0`); keep the Python.
pub fn read(asm: &[char]) -> Option<Vec<(i128, Vec<char>, usize)>> {
    let lines: Vec<Vec<char>> = splitlines(asm)
        .iter()
        .map(|l| {
            let after: &[char] = match l.windows(2).position(|w| w == ['*', '/']) {
                Some(p) => &l[p + 2..],
                None => l,
            };
            strip(after).to_vec()
        })
        .collect();
    let (reg, num) = (cs(REG), cs(NUM));
    let jump = rx(&[&cs(r"\b(?:jal|jalr|j|b\w*)\b")], 0);
    let mut result: Vec<(i128, Vec<char>, usize)> = vec![];
    for i in 0..lines.len().min(24) {
        let load = match full(&[&cs(r"lw\s+("), &reg, &cs(r"),\s*("), &num, &cs(r")\(\$a0\)")], &lines[i]) {
            Some(m) => m,
            None => continue,
        };
        let (load1, load2) = (group(&lines[i], &load, 1), group(&lines[i], &load, 2));
        let mut slot = None;
        for text in &lines[(i + 1).min(lines.len())..(i + 8).min(lines.len())] {
            if let Some(save) = full(&[&cs(r"sw\s+"), &escape(&load1), &cs(r",\s*("), &num, &cs(r")\(\$sp\)")], text) {
                slot = Some(group(text, &save, 1));
                break;
            }
            if jump.search(text, 0).is_some() {
                break;
            }
        }
        let slot = match slot {
            Some(s) => s,
            None => continue,
        };
        for (j, text) in lines.iter().enumerate() {
            let restore = match full(&[&cs(r"lw\s+("), &reg, &cs(r"),\s*"), &escape(&slot), &cs(r"\(\$sp\)")], text) {
                Some(m) => m,
                None => continue,
            };
            let restore1 = group(text, &restore, 1);
            for k in j + 1..(j + 6).min(lines.len()) {
                let store = match full(&[&cs(r"sw\s+"), &escape(&restore1), &cs(r",\s*"), &escape(&load2), &cs(r"\(("), &reg, &cs(r")\)")], &lines[k]) {
                    Some(m) => m,
                    None => continue,
                };
                let store1 = group(&lines[k], &store, 1);
                let redefined = rx(&[&cs(r"\w+\s+"), &escape(&restore1), &cs(",")], 0);
                if lines[j + 1..k].iter().any(|x| redefined.match_at(x, 0).is_some()) {
                    continue;
                }
                let mut calls = vec![];
                for p in j.max(k.saturating_sub(2))..(k + 2).min(lines.len()) {
                    // fullmatch of `jal\s+(\w+)`
                    if let Some(m) = full(&[&cs(r"jal\s+(\w+)")], &lines[p]) {
                        calls.push((p, group(&lines[p], &m, 1)));
                    }
                }
                if calls.len() != 1 {
                    continue;
                }
                let (p, callee) = calls.remove(0);
                let at = k.max(p);
                let zero_pat = [cs(r"sw\s+\$zero,\s*"), escape(&load2), cs(r"\("), escape(&store1), cs(r"\)")];
                let zp: Vec<&[char]> = zero_pat.iter().map(|v| &v[..]).collect();
                if !lines[(at + 1).min(lines.len())..(at + 6).min(lines.len())].iter().any(|x| full(&zp, x).is_some()) {
                    continue;
                }
                let same = [cs(r"jal\s+"), escape(&callee)];
                let sp: Vec<&[char]> = same.iter().map(|v| &v[..]).collect();
                let ordinal = lines[..p + 1].iter().filter(|x| full(&sp, x).is_some()).count();
                let offset = int0(&load2)?;
                let entry = (offset, callee, ordinal);
                if !result.contains(&entry) {
                    result.push(entry);
                }
            }
        }
    }
    result.truncate(2);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_pointer_lifetime.read" => {
            let asm = text(a[0]);
            Some(read(&asm).map_or("ni".into(), |v| list(&v, |(o, c, n)| tuple(&[o.to_string(), s(c), n.to_string()]))))
        }
        _ => None,
    }
}
