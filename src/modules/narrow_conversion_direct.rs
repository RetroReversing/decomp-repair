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

/// `_conversions(clean, low, high)`: (start, end) of each inner `(s32) ` cast to drop.
fn conversions(clean: &[char], low: usize, high: usize) -> Option<Vec<(usize, usize)>> {
    let cast = re(&format!(
        r"\(\s*{NARROW}\s*\)\s*\((\s*\(\s*(?:s32|u32|int|unsigned\s+int)\s*\)\s*)"
    ));
    let mut out = vec![];
    for hit in finditer(&cast, clean, low, high) {
        let (s, e) = (hit[2].unwrap(), hit[3].unwrap());
        if close(clean, s as isize - 1, &['('], &[')'])? < 0 {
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
