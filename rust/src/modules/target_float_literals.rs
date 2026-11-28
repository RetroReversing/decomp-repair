//! target_float_literals.py: the function's literals written as the single-precision constants the target builds.
//! `variants` answers `None` (keep the Python) for a `lui`/`ori` literal Python would reject (`int(x, 0)` on a decimal
//! with a leading zero, a word above 32 bits).
use super::csource::splitlines;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, lstrip, re, rstrip, slice, slice_from, span, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const CLOSE: f64 = 0.002;

/// `int(s, 0)` for `0[xX][0-9a-fA-F]+|\d+`: `Err` when Python raises or the value leaves `u64`.
fn int0(s: &[char]) -> Result<u64, ()> {
    let t: String = s.iter().collect();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) { return u64::from_str_radix(h, 16).map_err(|_| ()); }
    if t.len() > 1 && t.starts_with('0') && t.chars().any(|c| c != '0') { return Err(()); }
    t.parse::<u64>().map_err(|_| ())
}

/// `target_floats(asm)`: the float words built in a register and moved to the FPU.
pub fn target_floats(asm: &[char]) -> Result<Vec<f64>, ()> {
    let comment = re(r"/\*.*?\*/");
    let mut lines: Vec<Text> = vec![];
    for line in splitlines(asm) {
        let mut out = vec![];
        let mut last = 0;
        for m in comment.find_all(line) {
            let (a, b) = span(&m, 0);
            out.extend_from_slice(&line[last..a]);
            out.push(' ');
            last = b;
        }
        out.extend_from_slice(&line[last..]);
        let t = rstrip(lstrip(&out)).to_vec();
        if !t.is_empty() { lines.push(t); }
    }
    let lui = re(r"\blui\s+(\$\w+)\s*,\s*(?:\(\s*0x([0-9A-Fa-f]+)\s*>>\s*16\s*\)|(0x[0-9A-Fa-f]+|\d+))");
    let ori = re(r"\bori\s+(\$\w+)\s*,\s*\1\s*,\s*(?:\(\s*0x[0-9A-Fa-f]+\s*&\s*0xFFFF\s*\)|(0x[0-9A-Fa-f]+|\d+))");
    let mut found: Vec<f64> = vec![];
    for (at, line) in lines.iter().enumerate() {
        let Some(high) = lui.search(line, 0) else { continue };
        let register = group(line, &high, 1).to_vec();
        let mut bits: u64 = if high[4].is_some() {
            u64::from_str_radix(&group(line, &high, 2).iter().collect::<String>(), 16).map_err(|_| ())?
        } else {
            (int0(group(line, &high, 3))? & 0xFFFF) << 16
        };
        let end = (at + 4).min(lines.len());
        for later in &lines[at + 1..end] {
            if let Some(low) = ori.search(later, 0) {
                if group(later, &low, 1) == register.as_slice() {
                    if high[4].is_none() {
                        if low[4].is_some() { bits |= int0(group(later, &low, 2))? & 0xFFFF; }
                    }
                    continue;
                }
            }
            let mt = re(&format!(r"\bmtc1\s+{}\s*,", escape(&register).iter().collect::<String>()));
            if mt.search(later, 0).is_some() {
                if bits > u32::MAX as u64 { return Err(()); }
                let value = f32::from_bits(bits as u32) as f64;
                if 1e-6 < value.abs() && value.abs() < 1e9 && !found.contains(&value) { found.push(value); }
                break;
            }
        }
    }
    Ok(found)
}

/// `format(value, '.{p}g')` for a positive finite value.
fn fmt_g(value: f64, p: usize) -> String {
    let sci = format!("{:.*e}", p - 1, value);
    let (mant, exp) = sci.split_once('e').unwrap();
    let x: i32 = exp.parse().unwrap();
    if x >= -4 && (x as i64) < p as i64 {
        let decimals = (p as i32 - 1 - x).max(0) as usize;
        let mut s = format!("{:.*}", decimals, value);
        if s.contains('.') { s = s.trim_end_matches('0').trim_end_matches('.').to_string(); }
        s
    } else {
        let m = if mant.contains('.') { mant.trim_end_matches('0').trim_end_matches('.') } else { mant };
        format!("{m}e{}{:02}", if x < 0 { '-' } else { '+' }, x.abs())
    }
}

/// `repr(float)` for a positive finite value.
fn py_repr(v: f64) -> String {
    let sci = format!("{:e}", v);
    let (mant, exp) = sci.split_once('e').unwrap();
    let x: i32 = exp.parse().unwrap();
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    if (-4..16).contains(&x) {
        let n = digits.len() as i32;
        if x >= 0 {
            if n <= x + 1 { format!("{digits}{}.0", "0".repeat((x + 1 - n) as usize)) }
            else { format!("{}.{}", &digits[..(x + 1) as usize], &digits[(x + 1) as usize..]) }
        } else {
            format!("0.{}{digits}", "0".repeat((-x - 1) as usize))
        }
    } else {
        let m = if digits.len() > 1 { format!("{}.{}", &digits[..1], &digits[1..]) } else { digits };
        format!("{m}e{}{:02}", if x < 0 { '-' } else { '+' }, x.abs())
    }
}

/// `spelled(value)`: the shortest float literal with this single-precision value's bits.
pub fn spelled(value: f64) -> String {
    let bits = (value as f32).to_bits();
    let mut text = String::new();
    for precision in 1..10 {
        text = fmt_g(value, precision);
        if (text.parse::<f64>().unwrap() as f32).to_bits() == bits { break; }
    }
    if text.contains('e') { text = py_repr(text.parse::<f64>().unwrap()); }
    if !text.contains('.') && !text.contains('e') { text.push_str(".0"); }
    text.push('f');
    text
}

/// `_factor(clean, start, end)`.
fn factor(clean: &[char], start: usize, end: usize) -> bool {
    let before = rstrip(slice(clean, 0, start));
    let after = lstrip(slice_from(clean, end));
    let scaled = (matches!(before.last(), Some('*' | '/')) && re(r"[\w)\]]\s*[*/]\Z").search(before, 0).is_some()) || matches!(after.first(), Some('*' | '/'));
    if !scaled { return false; }
    let mut depth = 0i32;
    for &c in slice(clean, start.saturating_sub(200), start) { depth += (c == '[') as i32 - (c == ']') as i32; }
    depth <= 0
}

/// `variants(source, name, asm='')`. `None`: a `lui`/`ori` operand Python's `int(x, 0)` would reject (keep the Python).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    if asm.is_empty() || re(r"\b(?:add|sub|mul|div)\.s\b|\bc\.\w+\.s\b").search(asm, 0).is_none() { return Some(vec![]); }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let words = target_floats(asm).ok()?;
    if words.is_empty() { return Some(vec![]); }
    let (mut floats, mut integers): (Vec<Edit>, Vec<Edit>) = (vec![], vec![]);
    let body = slice(&part.clean, part.opening, part.end);
    let number_re = re(r"(?<![\w.])((?:\d+\.\d*|\.\d+)(?:[eE][+-]?\d+)?|\d+[eE][+-]?\d+|\d+)([fF]?)(?![\w.])");
    for m in finditer(&number_re, body, 0, body.len()) {
        let number: String = group(body, &m, 1).iter().collect();
        let suffix = group(body, &m, 2);
        let (ms, me) = span(&m, 0);
        let (start, end) = (part.opening + ms, part.opening + me);
        let value: f64 = number.parse().ok()?;
        let mut best: Option<f64> = None;
        for &w in &words {
            if value != 0.0 && (w.abs() - value).abs() <= value * CLOSE && w > 0.0 {
                if best.map_or(true, |b| (w - value).abs() < (b - value).abs()) { best = Some(w); }
            }
        }
        let Some(word) = best else { continue };
        let text = spelled(word);
        if slice(source, start, end).iter().collect::<String>() == text { continue; }
        if number.chars().all(|c| c.is_ascii_digit()) && suffix.is_empty() {
            if value >= 2.0 && word == value && factor(&part.clean, start, end) { integers.push((start, end, cs(&text))); }
        } else {
            floats.push((start, end, cs(&text)));
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |t: Text| { let e = (cs("target_float_literals"), t); if !out.contains(&e) { out.push(e); } };
    if !floats.is_empty() { push(edit(source, &floats)); }
    if !integers.is_empty() {
        let mut all = floats.clone();
        all.extend(integers.iter().cloned());
        push(edit(source, &all));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "target_float_literals.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
