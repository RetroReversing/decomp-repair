//! late_param_narrow.py: a parameter the target copies only after it has loaded the stack parameters, declared narrow.
//! Public: [`late_copies`]`(asm)` and [`variants`]`(source, name, asm, arch)`. Complete. `None` (`ni`) only where the Python
//! raises (`int(x, 0)` of a decimal with a leading zero or a non-ASCII digit, or a number beyond an `i128`).
use super::csource::{blank, find, splitlines};
use super::integer_repair_support::{split_args, IDENT};
use super::pattern_repairs::{close, group, re, slice, span};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type R<T> = Option<T>;

const FAMILY: &str = "late_param_narrow";
const LIMIT: usize = 4;
const WORD: &str = r"(?:s32|u32|int|unsigned\s+int|unsigned)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

/// Python's `int(text, 0)` for the `0x...`/decimal numbers these patterns capture.
fn int0(t: &[char]) -> R<i128> {
    let s = st(t);
    if !s.is_ascii() {
        return None;
    }
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return i128::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return None; // `int('012', 0)` raises
    }
    s.parse::<i128>().ok()
}

/// `late_copies(asm)`: the positions (1-3) whose copy into a saved register follows a stack parameter's load in the prologue.
pub fn late_copies(asm: &[char]) -> R<BTreeSet<i128>> {
    let line_re = re(r"^\s*(?:/\*.*?\*/)?\s*([a-z][\w.]*)\s*([^\n]*)$");
    let frame_re = re(r"\$sp\s*,\s*\$sp\s*,\s*-(0x[0-9a-fA-F]+|\d+)");
    let load_re = re(r"\$\w+\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)");
    let copy_re = re(r"\$(?:s[0-7]|fp|s8)\s*,\s*\$a([1-3])(?:\s*,\s*\$zero)?\s*$");
    let (mut frame, mut loaded, mut late): (i128, bool, BTreeSet<i128>) = (0, false, BTreeSet::new());
    for line in splitlines(asm) {
        let Some(m) = line_re.match_at(line, 0) else { continue };
        let op = st(group(line, &m, 1));
        let args = super::csource::strip(group(line, &m, 2));
        if op.starts_with('j') || op.starts_with('b') {
            break;
        }
        let ops = op.as_str();
        let found = if ops == "addiu" || ops == "addu" { frame_re.search(args, 0) } else { None };
        if let Some(f) = found {
            frame = int0(group(args, &f, 1))?;
        } else if matches!(ops, "lw" | "lhu" | "lbu" | "lh" | "lb") && frame != 0 {
            if let Some(f) = load_re.search(args, 0) {
                loaded |= int0(group(args, &f, 1))? >= frame + 16;
            }
        } else if matches!(ops, "addu" | "move" | "or") && loaded {
            if let Some(f) = copy_re.match_at(args, 0) {
                late.insert(int0(group(args, &f, 1))?);
            }
        }
    }
    Some(late)
}

/// `variants(source, name, asm='', arch='mips')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], arch: Option<&[char]>) -> R<Vec<(String, Text)>> {
    if arch != Some(&cs("mips")[..]) || asm.is_empty() {
        return Some(vec![]);
    }
    let late = late_copies(asm)?;
    let sp = find(source, name);
    let Some(sp) = sp.filter(|_| !late.is_empty()) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = clean[sp.0.min(clean.len())..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| sp.0 + p);
    let head = opening.and_then(|o| {
        let r = re(&format!(r"\b{}\s*\(", st(&super::escape(name))));
        let region = slice(&clean, sp.0, o);
        r.search(region, 0).map(|m| m[1].unwrap())
    });
    let (Some(opening), Some(head)) = (opening, head) else { return Some(vec![]) };
    let start = sp.0 + head - 1;
    let Some(end) = close(&clean, start, '(', ')') else { return Some(vec![]) };
    let params: Vec<(usize, usize)> = split_args(slice(&clean, start + 1, end - 1)).iter().map(|&(a, b)| (start + 1 + a, start + 1 + b)).collect();
    let floaty = re(r"\b(?:f32|f64|float|double|long\s+long|s64|u64)\b");
    if params.iter().any(|&(a, b)| floaty.search(slice(&clean, a, b), 0).is_some()) {
        return Some(vec![]);
    }
    let body = slice(&clean, opening, sp.1);
    let mut result: Vec<(String, Text)> = vec![];
    let sum_a = |p: &str| re(&format!(r"\b({IDENT})\s*\+=\s*{p}\s*;"));
    let sum_b = re(&format!(r"\b({IDENT})\s*=\s*({IDENT})\s*\+\s*({IDENT})\s*;"));
    for &position in &late {
        let position = position as usize;
        if position >= params.len() {
            continue;
        }
        let (low, high) = params[position];
        let Some(declared) = fullmatch(&format!(r"\s*({WORD})\s+({IDENT})\s*"), slice(&clean, low, high)) else { continue };
        let region = slice(&clean, low, high);
        let param: Text = group(region, &declared, 2).to_vec();
        let mut sums: BTreeSet<Text> = BTreeSet::new();
        for m in sum_a(&st(&param)).find_all(body) {
            sums.insert(body[m[2].unwrap()..m[3].unwrap()].to_vec());
        }
        for m in sum_b.find_all(body) {
            let (a, b, c) = (&body[m[2].unwrap()..m[3].unwrap()], &body[m[4].unwrap()..m[5].unwrap()], &body[m[6].unwrap()..m[7].unwrap()]);
            let want: BTreeSet<&[char]> = [a, &param[..]].into_iter().collect();
            let have: BTreeSet<&[char]> = [b, c].into_iter().collect();
            if want == have {
                sums.insert(a.to_vec());
            }
        }
        sums.remove(&param);
        let mut locals: Vec<(usize, usize)> = vec![];
        for local in &sums {
            let pat = re(&format!(r"(?m)^[ \t]*({WORD})\s+{}\s*(?=[;=])", st(local)));
            if let Some(h) = pat.search(body, 0) {
                let (a, b) = span(&h, 1);
                locals.push((opening + a, opening + b));
            }
        }
        let options: Vec<Vec<(usize, usize)>> = if locals.is_empty() { vec![vec![]] } else { vec![locals.clone(), vec![]] };
        for places in options {
            for width in ["u16", "s16"] {
                let (ds, de) = span(&declared, 1);
                let mut edits = vec![(low + ds, low + de)];
                edits.extend(places.iter().copied());
                edits.sort();
                let mut text = source.to_vec();
                for &(a, b) in edits.iter().rev() {
                    let mut t = text[..a.min(text.len())].to_vec();
                    t.extend(cs(width));
                    t.extend_from_slice(&text[b.min(text.len())..]);
                    text = t;
                }
                let item = (FAMILY.to_string(), text);
                if !result.contains(&item) {
                    result.push(item);
                }
            }
        }
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "late_param_narrow.late_copies" => {
            if a.len() != 1 || a[0] == "none" {
                return Some("ni".into());
            }
            Some(late_copies(&text(a[0])).map_or("ni".into(), |l| list(&l.iter().collect::<Vec<_>>(), |x| format!("{x}"))))
        }
        "late_param_narrow.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let asm = a.get(2).map_or(vec![], |x| if *x == "none" { vec![] } else { text(x) });
            let arch = a.get(3).map_or(Some(cs("mips")), |x| (*x != "none").then(|| text(x)));
            Some(variants(&text(a[0]), &text(a[1]), &asm, arch.as_deref()).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
