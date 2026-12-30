//! narrow_conversion_direct.py: `(T) ((s32) EXPR)` written as `(T) (EXPR)`, alone and with the masked word update
//! after it written through a reused integer local. `None` (keep the Python) only where a c_scan walker raises.
use super::c_scan::close;
use super::dead_scratch_reuse::valid;
use super::escape;
use super::integer_repair_support::{decl_regex, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice};

type Text = Vec<char>;

const FAMILY: &str = "narrow_conversion_direct";
const REUSE: &str = "narrow_conversion_rmw_reuse";
const LIMIT: usize = 8;
const PER_CONVERSION: usize = 3;
const NARROW: &str = r"(?:[su]8|[su]16|(?:un)?signed\s+(?:char|short)|char|short)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

/// Whether the one operand a cast at `at` binds reaches the `)` that closes the conversion: dropping the cast then
/// changes no `>>`, `/` or comparison between it and another operand.
fn whole(clean: &[char], at: usize, high: usize) -> bool {
    operand_end(clean, at, high).is_some_and(|end| clean[end..high].iter().find(|c| !c.is_whitespace()) == Some(&')'))
}

/// Whether dropping the inner cast at `s..e` of `(T) ((c) X ...)` leaves the value: `X >> K` whose kept bits all come
/// from `X` (K plus the width of `T` is at most 32), `X` already an `int` under `(s32)`, or `(u32) X / KU`.
fn same_value(clean: &[char], outer: usize, s: usize, e: usize, high: usize) -> bool {
    let cast: String = clean[s..e].iter().collect();
    let head: String = clean[outer..s].iter().collect();
    let width = if head.contains('8') || head.contains("char") { 8 } else { 16 };
    let Some(end) = operand_end(clean, e, high) else { return false };
    let rest: String = clean[end..high.min(end + 24)].iter().collect();
    let rest = rest.trim_start();
    let number = |t: &str| t.strip_prefix("0x").map_or_else(|| t.parse::<u32>().ok(), |h| u32::from_str_radix(h, 16).ok());
    if let Some(shift) = rest.strip_prefix(">>").and_then(|r| r.split_once(')')).map(|(k, _)| k.trim()) {
        if number(shift).is_some_and(|k| k + width <= 32) {
            return true;
        }
    }
    let operand: String = clean[e..end].iter().collect();
    // a value masked below the sign bit reads the same signed or unsigned
    let masked = re(r"^\([^()]*&\s*(?:0x[0-7]?[0-9A-Fa-f]{1,7}|\d{1,9})\s*\)$").match_at(&operand.trim().chars().collect::<Vec<_>>(), 0).is_some();
    let nonnegative = re(r"^\s*(?:>>|[/%]\s*(?:\(\s*u(?:8|16)\s*\)|[1-9]))").match_at(&rest.chars().collect::<Vec<_>>(), 0).is_some();
    if masked && nonnegative {
        return true;
    }
    let unsigned = cast.contains("u32") || cast.contains("unsigned");
    if unsigned {
        let divisor = rest.strip_prefix('/').or_else(|| rest.strip_prefix('%')).and_then(|r| r.split_once(')'));
        return divisor.is_some_and(|(k, _)| k.trim().strip_suffix('U').is_some_and(|k| number(k).is_some()));
    }
    int_already(operand.trim())
}

/// A field of 8 or 16 bits, or such a field shifted by a constant: an `int` without a cast.
fn int_already(operand: &str) -> bool {
    let field = r"M2C_FIELD\([^;]*,\s*[su](?:8|16)\s*\*\s*,\s*-?\w+\s*\)";
    let shape = format!(r"(?:{field}|\(\s*{field}\s*(?:<<|>>|\*|\+|-)\s*(?:0x)?\w+\s*\))$");
    let chars: Vec<char> = operand.chars().collect();
    re(&shape).match_at(&chars, 0).is_some()
}

/// Where the operand a cast at `at` binds ends.
fn operand_end(clean: &[char], mut at: usize, high: usize) -> Option<usize> {
    let prefix = re(r"\s*(?:[-~!*&]\s*|\(\s*(?:s8|u8|s16|u16|s32|u32|int|f32|f64)\s*\**\s*\)\s*)*");
    at = prefix.match_at(clean, at).and_then(|m| m[1]).unwrap_or(at);
    let word = re(r"(?:\.|->)?\w+");
    let start = at;
    while at < high {
        if clean[at] == '(' || clean[at] == '[' {
            let right = if clean[at] == '(' { ')' } else { ']' };
            at = close(clean, at as isize, &[clean[at]], &[right]).filter(|&e| e >= 0)? as usize + 1;
        } else if let Some(m) = word.match_at(clean, at) {
            at = m[1].unwrap();
        } else {
            break;
        }
    }
    (at > start).then_some(at)
}

/// `_conversions(clean, low, high)`: (start, end) of each inner `(s32) ` cast to drop.
fn conversions(clean: &[char], low: usize, high: usize) -> Option<Vec<(usize, usize)>> {
    let cast = re(&format!(
        r"\(\s*{NARROW}\s*\)\s*\((\s*\(\s*(?:s32|u32|int|unsigned\s+int)\s*\)\s*)"
    ));
    let mut out = vec![];
    for hit in finditer(&cast, clean, low, high) {
        let (s, e) = (hit[2].unwrap(), hit[3].unwrap());
        if close(clean, s as isize - 1, &['('], &[')'])? < 0 || !(whole(clean, e, high) || same_value(clean, hit[0].unwrap(), s, e, high)) {
            continue;
        }
        out.push((s, e));
    }
    Some(out)
}

/// `_update(clean, start, high)`: `(t, (first, last))` of the first `t = W OP K; W = t OP2 K2;` pair in the same block.
fn update(clean: &[char], start: usize, high: usize) -> Option<(Text, (usize, usize))> {
    let pair = re(&format!(
        r"\n[ \t]*({IDENT})[ \t]*=[ \t]*([^;=\n]+?)[ \t]*[&|^][ \t]*[^;\n]+;[ \t]*\n[ \t]*([^;=\n]+?)[ \t]*=[ \t]*\1[ \t]*[&|^][ \t]*[^;\n]+;"
    ));
    let mut depth = 0i64;
    for i in start..high {
        let c = clean[i];
        if c == '{' || c == '}' {
            if c == '}' {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            } else {
                depth += 1;
            }
            continue;
        }
        if depth != 0 || c != '\n' {
            continue;
        }
        let region = &clean[i..high];
        if let Some(m) = pair.match_at(region, 0) {
            if squash(group(region, &m, 2)) == squash(group(region, &m, 3)) {
                return Some((group(region, &m, 1).to_vec(), (i + m[2].unwrap(), i + m[1].unwrap())));
            }
        }
    }
    None
}

/// `variants(source, name)`: `None` to keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let (clean, low, high) = (&part.clean, part.opening + 1, part.end);
    let integers: Vec<Text> = finditer(&decl_regex(), clean, low, high).iter().map(|m| group(clean, m, 2).to_vec()).collect();
    let mut out: Vec<(String, Text)> = vec![];
    for (start, end) in conversions(clean, low, high)? {
        let direct: Text = [&source[..start], &source[end..]].concat();
        out.push((FAMILY.into(), direct.clone()));
        let Some((temp, (first, last))) = update(clean, end, high) else { continue };
        if !integers.contains(&temp) {
            continue;
        }
        let shift = end - start;
        let mut candidates: Vec<(usize, Text)> = vec![];
        let mut seen: Vec<&Text> = vec![];
        for other in &integers {
            if seen.contains(&other) {
                continue;
            }
            seen.push(other);
            if *other == temp || re(&format!(r"(?&)\s*{}\b", esc(other))).search(slice(clean, low, high), 0).is_some() {
                continue;
            }
            if !valid(clean, low, high, other, first, last)? {
                continue;
            }
            let later = re(&format!(r"(?<![\w.>]){}(?!\w)", esc(other))).search(slice(clean, last, high), 0);
            candidates.push((later.map_or(high, |m| m[0].unwrap()), other.clone()));
        }
        candidates.sort();
        let find_temp = re(&format!(r"(?<![\w.>]){}(?!\w)", esc(&temp)));
        for (_, other) in candidates.into_iter().take(PER_CONVERSION) {
            let seg = &source[first..last];
            let mut stretch: Text = vec![];
            let mut at = 0;
            for m in find_temp.find_all(seg) {
                stretch.extend_from_slice(&seg[at..m[0].unwrap()]);
                stretch.extend_from_slice(&other);
                at = m[1].unwrap();
            }
            stretch.extend_from_slice(&seg[at..]);
            out.push((REUSE.into(), [&direct[..first - shift], &stretch[..], &direct[last - shift..]].concat()));
        }
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for it in out {
        if !uniq.contains(&it) {
            uniq.push(it);
        }
    }
    uniq.truncate(LIMIT);
    Some(uniq)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::cs;
    use super::fmt::*;
    match name {
        "narrow_conversion_direct.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_casts_that_decide_a_sign() {
        let child = |expr: &str| {
            let src: Vec<char> = format!("void f(s32 x) {{\n    g = (s16) ({expr});\n}}\n").chars().collect();
            let name: Vec<char> = "f".chars().collect();
            !variants(&src, &name).unwrap_or_default().is_empty()
        };
        assert!(child("(s32) x"));
        assert!(child("(u32) (x & 0xFF) >> 0x18"));
        assert!(child("(s32) (M2C_FIELD(x, u8 *, 1) * 3) / 127"));
        assert!(!child("(u32) x >> 0x1F"));
        assert!(!child("(u32) x / y"));
        assert!(!child("(s32) (h - 2.0f) | 0x80000000"));
    }
}
