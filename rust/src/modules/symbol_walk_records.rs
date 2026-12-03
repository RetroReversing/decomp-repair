//! symbol_walk_records.py: a pointer stepped across part of a global array until an end address, written as an index over
//! an array of records. Complete except where the Python raises (a decimal literal with a leading zero, a literal over
//! 128 bits, a field type `f8`/`f16` that the size table lacks): those answer `ni`.
use super::cs;
use super::hoisted_invariant_inline::loops;
use super::integer_repair_support::{address_taken, edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, lstrip, py_int, re, re_m, slice, Edit};

type Text = Vec<char>;

const FAMILY: &str = "symbol_walk_records";
const LIMIT: usize = 4;
const BYTES: &str = r"(?:s8|u8|char)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_number(text)`: `int(text.rstrip('uUlL'), 0)`; `None` where Python raises (or overflows i128).
fn number(text: &[char]) -> Option<i128> {
    let mut n = text.len();
    while n > 0 && "uUlL".contains(text[n - 1]) {
        n -= 1;
    }
    let t = &text[..n];
    if t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(&t[2..], 16);
    }
    if !t.is_empty() && t.iter().all(|&c| c == '0') {
        return Some(0);
    }
    if t.first() == Some(&'0') {
        return None;
    }
    py_int(t, 10)
}

fn size(kind: &str) -> Option<i128> {
    match kind {
        "s8" | "u8" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" => Some(4),
        _ => None,
    }
}

/// `_record(tag, members, stride)`: `Err(())` is the KeyError of an unknown type; `Ok(None)` the refusal.
fn record(tag: &str, members: &[(i128, String)], stride: i128) -> Result<Option<String>, ()> {
    let mut sorted: Vec<&(i128, String)> = members.iter().collect();
    sorted.sort();
    let (mut lines, mut at) = (vec![], 0i128);
    for (offset, kind) in sorted {
        let sz = if *offset < at { 0 } else { size(kind).ok_or(())? };
        if *offset < at || offset % sz != 0 || offset + sz > stride {
            return Ok(None);
        }
        if *offset > at {
            lines.push(format!("    u8 pad{:X}[{}];", at, offset - at));
        }
        lines.push(format!("    {} unk{:X};", kind, offset));
        at = offset + sz;
    }
    if stride > at {
        lines.push(format!("    u8 pad{:X}[{}];", at, stride - at));
    }
    Ok(Some(format!("typedef struct {{\n{}\n}} {};\n", lines.join("\n"), tag)))
}

/// `variants(source, name)`; `None` where the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let mut out: Vec<(String, Text)> = vec![];
    let set = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=\s*&?({IDENT})\s*\+\s*({NUMBER})\s*;"));
    let continue_re = re(r"\bcontinue\b");
    for setup in finditer(&set, clean, part.opening, part.end) {
        let pointer = st(group(clean, &setup, 1));
        let symbol = st(group(clean, &setup, 2));
        if re(&format!(r"\bextern\s+{BYTES}\s+{symbol}\s*\[\s*\]\s*;")).search(clean, 0).is_none() {
            continue;
        }
        let inner = slice(clean, part.opening, part.end);
        if re(&format!(r"\b(?:void|{BYTES})\s*\*\s*{pointer}\s*;")).search(inner, 0).is_none() || address_taken(inner, &cs(&pointer)) {
            continue;
        }
        let set_end = setup[1].unwrap();
        let Some(do_) = re(r"\bdo\s*\{").search(slice(clean, set_end, part.end), 0) else { continue };
        let brace = set_end + do_[1].unwrap() - 1;
        let Some(end) = close(clean, brace, '{', '}') else { continue };
        if end > part.end {
            continue;
        }
        let test_re = re(&format!(
            r"\s*while\s*\(\s*\(\s*u32\s*\)\s*{pointer}\s*<\s*\(\s*u32\s*\)\s*\(\s*&?{symbol}\s*\+\s*({NUMBER})\s*\)\s*\)\s*;"
        ));
        let test = test_re.match_at(clean, end);
        let body_end = clean[brace..end].iter().rposition(|&c| c == '}').map(|i| brace + i);
        let Some(body_end) = body_end else { return None };
        let step_re = re(&format!(r"(?<=[;{{}}])\s*{pointer}\s*\+=\s*({NUMBER})\s*;\s*\Z"));
        let step = step_re.search(&clean[..body_end], 0);
        let (Some(test), Some(step)) = (test, step) else { continue };
        if step[0].unwrap() < brace {
            continue;
        }
        let first = number(group(clean, &setup, 3))?;
        let stride = number(group(clean, &step, 1))?;
        let limit = number(group(clean, &test, 1))?;
        if stride == 0 || first % stride != 0 || limit % stride != 0 || limit <= first {
            continue;
        }
        let field = re(&format!(r"M2C_FIELD\(\s*{pointer}\s*,\s*([suf](?:8|16|32))\s*\*\s*,\s*({NUMBER})\s*\)"));
        let uses = finditer(&field, clean, brace, step[0].unwrap());
        if uses.is_empty() || re(&format!(r"\b{pointer}\b")).find_all(inner).len() != uses.len() + 4 {
            continue;
        }
        let nested = loops(clean, brace + 1, body_end);
        if finditer(&continue_re, clean, brace, body_end).iter().any(|hit| !nested.iter().any(|&(a, b)| a < hit[0].unwrap() && hit[0].unwrap() < b)) {
            continue;
        }
        let mut members: Vec<(i128, String)> = vec![];
        let mut broke = false;
        for u in &uses {
            let off = number(group(clean, u, 2))?;
            let ty = st(group(clean, u, 1));
            match members.iter().find(|m| m.0 == off) {
                Some(m) if m.1 != ty => {
                    broke = true;
                    break;
                }
                Some(_) => {}
                None => members.push((off, ty)),
            }
        }
        if !broke {
            let tag = format!("{symbol}_row");
            let index = format!("{pointer}_index");
            let Some(rec) = record(&tag, &members, stride).ok()? else { continue };
            // `Err` above is the KeyError of an unknown member type: `.ok()?` answers `ni`.
            if re(&format!(r"\b(?:{tag}|{index})\b")).search(clean, 0).is_some() {
                continue;
            }
            let mut changes: Vec<Edit> = vec![];
            for u in &uses {
                let o = number(group(clean, u, 2))?;
                changes.push((u[0].unwrap(), u[1].unwrap(), cs(&format!("(({tag} *) {symbol})[{index}].unk{o:X}"))));
            }
            changes.push((setup[2].unwrap(), set_end, cs(&format!("{index} = {};", first / stride))));
            let sw = &clean[step[0].unwrap()..step[1].unwrap()];
            changes.push((step[0].unwrap() + sw.len() - lstrip(sw).len(), step[1].unwrap(), cs(&format!("{index}++;\n    "))));
            let tw = &clean[test[0].unwrap()..test[1].unwrap()];
            changes.push((test[0].unwrap() + tw.len() - lstrip(tw).len(), test[1].unwrap(), cs(&format!("while ({index} < {});", limit / stride))));
            changes.push((part.opening + 1, part.opening + 1, cs(&format!("\n    u32 {index};"))));
            let function = clean[..part.opening].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let defs = finditer(&re_m(&format!(r"^[^\n;{{}}#]*\b{}\s*\(", st(name))), &clean[..part.opening], 0, part.opening);
            let at = defs.last().map_or(function, |d| d[0].unwrap());
            changes.push((at, at, cs(&rec)));
            out.push((FAMILY.to_string(), edit(source, &changes)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_walk_records.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
