//! field_copy_to_head.py: one field copied from another record, written first in its run of stores.
//! `None` (keep the Python): where the Python raises (`int(offset, 0)` of a decimal with a leading zero, no `}`,
//! an unbalanced run), which `statement_slide`'s helpers report as `Err`.
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, re};
use super::statement_slide::{cells, commutes, runs, FIELD_P, REACH};
use super::wave3_m_util::{fullmatch, grp, int0, strip};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "field_copy_to_head";
const LIMIT: usize = 8;
const BELOW_LIMIT: usize = 12;

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}

/// `_is_copy(text)`: `Err` where the Python raises.
fn is_copy(text: &[char]) -> Result<bool, ()> {
    let c = cells(text);
    let mut end = c.len();
    while end > 0 && matches!(c[end - 1], ';' | ' ' | '\t' | '\n') { end -= 1; }
    let c = &c[..end];
    let Some(eq) = c.iter().position(|&ch| ch == '=') else { return Ok(false) };
    let (left, right) = (&c[..eq], &c[eq + 1..]);
    let Some(to) = fullmatch(&[&cs(FIELD_P)], 0, strip(left)) else { return Ok(false) };
    let left_s = strip(left);
    let came = finditer(&re(FIELD_P), right, 0, right.len());
    if came.len() != 1 { return Ok(false); }
    let came = &came[0];
    if came[1].unwrap() != super::wave3_m_util::rstrip(right).len() { return Ok(false); }
    let casts: Text = right[..came[0].unwrap()].iter().copied().filter(|&ch| ch != '(' && ch != ')').collect();
    let casts: String = strip(&casts).iter().collect();
    if !["", "s8", "u8", "s16", "u16", "s32", "u32", "f32"].contains(&casts.as_str()) { return Ok(false); }
    if grp(right, came, 1).unwrap() == grp(left_s, &to, 1).unwrap() { return Ok(false); }
    let a = int0(grp(right, came, 3).unwrap())?.ok_or(())?;
    let b = int0(grp(left_s, &to, 3).unwrap())?.ok_or(())?;
    Ok(a == b)
}

/// `_moved(source, first, start, end)`.
fn moved(source: &[char], first: usize, start: usize, end: usize) -> Text {
    let nl = |hi: usize| source[..hi].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent = sl(source, nl(first), first);
    let gap: Text = if strip(indent).is_empty() { let mut g = vec!['\n']; g.extend_from_slice(indent); g } else { vec![' '] };
    let line = nl(start);
    let cut = if strip(sl(source, line, start)).is_empty() && source.get(end) == Some(&'\n') { line } else { start };
    let stop = if cut == line && cut != start { end + 1 } else { end };
    let mut out = sl(source, 0, first).to_vec();
    out.extend_from_slice(sl(source, start, end));
    out.extend(gap);
    out.extend_from_slice(sl(source, first, cut));
    out.extend_from_slice(sl(source, stop, source.len()));
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let last = clean[part.opening..part.end.min(clean.len())].iter().rposition(|&c| c == '}')? + part.opening;
    let (mut heads, mut below): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
    for run in runs(clean, part.opening + 1, last).ok()? {
        for (index, &(start, end)) in run.iter().enumerate() {
            let text = sl(clean, start, end);
            if index <= REACH || !is_copy(text).ok()? { continue; }
            let mut top = index;
            while top > 0 && commutes(sl(clean, run[top - 1].0, run[top - 1].1), text).ok()? { top -= 1; }
            if index - top <= REACH { continue; }
            heads.push(moved(source, run[top].0, start, end));
            if index > REACH {
                for place in top + 1..index - REACH { below.push(moved(source, run[place].0, start, end)); }
            }
        }
    }
    heads.truncate(LIMIT);
    below.truncate(BELOW_LIMIT);
    Some(heads.into_iter().chain(below).map(|c| (FAMILY.to_string(), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "field_copy_to_head.variants" => {
            let ffi = is_ffi(a);
            if a.len() != 2 { return Some("ni".into()); }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            Some(variants(&source, &fname).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
