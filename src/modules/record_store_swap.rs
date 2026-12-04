//! record_store_swap.py: two adjacent stores into one record swapped, when one value is read through another pointer.
//! `variants` returns `None` where the Python raises (`int('010', 0)` on an offset) or reads an offset beyond 128 bits.
use super::jutil::*;
use super::{cs, csource, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

const FAMILY: &str = "record_store_swap";
const LIMIT: usize = 24;

fn width(t: &[char]) -> Option<usize> {
    let name: String = csource::strip(t).iter().collect();
    if name.ends_with('*') {
        return Some(4);
    }
    match name.as_str() {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" | "int" => Some(4),
        _ => None,
    }
}

/// `_interval`: `Err` where Python raises; `Ok(None)` for an unknown type.
fn interval(type_name: &[char], off: &[char]) -> Result<Option<(u128, u128)>, ()> {
    let w = width(type_name);
    let at = int0(off).ok_or(())?;
    Ok(w.map(|w| (at, at + w as u128)))
}

const FIELD: &str = r"M2C_FIELD\(\s*(?P<base>[A-Za-z_]\w*)\s*,\s*(?P<type>[\w ]+?\**)\s*\*\s*,\s*(?P<off>0[xX][0-9a-fA-F]+|\d+)\s*\)";

struct Store {
    start: usize,
    end: usize,
    base: Vec<char>,
    ty: Vec<char>,
    off: Vec<char>,
    value: Vec<char>,
}

fn field(re: &Regex, t: &[char], m: &[Option<usize>]) -> (Vec<char>, Vec<char>, Vec<char>) {
    (named(re, t, m, "base").unwrap().to_vec(), named(re, t, m, "type").unwrap().to_vec(), named(re, t, m, "off").unwrap().to_vec())
}

fn independent(one: &Store, other: &Store, read_re: &Regex) -> Result<bool, ()> {
    let written = interval(&other.ty, &other.off)?.unwrap();
    for r in read_re.find_all(&one.value) {
        let (base, ty, off) = field(read_re, &one.value, &r);
        let span = interval(&ty, &off)?;
        if base == other.base && (span.is_none() || (span.unwrap().0 < written.1 && written.0 < span.unwrap().1)) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let store_re = rx(&[&cs(r"^[ \t]*"), &cs(FIELD), &cs(r"[ \t]*=(?!=)[ \t]*(?P<value>[^;{}]*);[ \t]*$")], MULTILINE);
    let read_re = rx(&[&cs(FIELD)], 0);
    let call = rx(&[&cs(r"\b(?!(?:s8|u8|s16|u16|s32|u32|f32|int|char|short|long|unsigned|signed|M2C_FIELD)\b)[A-Za-z_]\w*\s*\(")], 0);
    let assign = rx(&[&cs(r"(?<![=!<>])=(?!=)")], 0);
    let stores: Vec<Store> = finditer(&store_re, &clean, span.0 as isize, span.1)
        .iter()
        .map(|m| {
            let (base, ty, off) = field(&store_re, &clean, m);
            Store { start: m[0].unwrap(), end: m[1].unwrap(), base, ty, off, value: named(&store_re, &clean, m, "value").unwrap().to_vec() }
        })
        .collect();
    let mut result = vec![];
    for w in stores.windows(2) {
        let (first, second) = (&w[0], &w[1]);
        if result.len() >= LIMIT {
            break;
        }
        let gap = &clean[first.end..second.start];
        if !csource::strip(gap).is_empty() || first.base != second.base {
            continue;
        }
        let a = interval(&first.ty, &first.off).ok()?;
        let b = interval(&second.ty, &second.off).ok()?;
        let (Some(a), Some(b)) = (a, b) else { continue };
        if a.0 < b.1 && b.0 < a.1 {
            continue;
        }
        let bad = |v: &[char]| {
            call.search(v, 0).is_some()
                || v.windows(2).any(|p| p == ['+', '+'] || p == ['-', '-'])
                || assign.search(v, 0).is_some()
        };
        if bad(&first.value) || bad(&second.value) {
            continue;
        }
        if !(independent(first, second, &read_re).ok()? && independent(second, first, &read_re).ok()?) {
            continue;
        }
        let mut other_pointer = false;
        for v in [&first.value, &second.value] {
            for r in read_re.find_all(v) {
                if named(&read_re, v, &r, "base").unwrap() != first.base.as_slice() {
                    other_pointer = true;
                }
            }
        }
        if !other_pointer {
            continue;
        }
        let text = join(&[
            &source[..first.start],
            &source[second.start..second.end],
            &source[first.end..second.start],
            &source[first.start..first.end],
            &source[second.end..],
        ]);
        result.push((cs(FAMILY), text));
    }
    let _ = py_isspace;
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "record_store_swap.variants" => Some(variants_out(variants(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
