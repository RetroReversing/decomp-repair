//! case_head_empty_loop.py: an empty `do { } while (0);` at the head of a `case`.
use super::c_scan::close;
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;

const FAMILY: &str = "case_head_empty_loop";
const LIMIT: usize = 6;
const EMPTY: &str = "do { } while (0);";

/// `rewrites(source, name)`. `None`: Python raises (`int('010', 0)` on a case value or number like `010`).
pub fn rewrites(source: &[char], name: &[char]) -> Option<Vec<Vec<char>>> {
    let Some((start, end)) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let label = rx(&[&cs(r"^([ \t]*)case[ \t]+(0x[0-9A-Fa-f]+|\d+)[ \t]*:[ \t]*\n")], MULTILINE);
    let skip = rx(&[&cs(r"\s*(?:case\b|default\b|break\b|do\s*\{\s*\}|\})")], 0);
    let nums = rx(&[&cs(r"(?<![\w.])(0x[0-9A-Fa-f]+|\d+)(?![\w.])")], 0);
    let switch = rx(&[&cs(r"\bswitch\b")], 0);
    let mut result = vec![];
    for hit in finditer(&label, &clean, start, end) {
        let hend = span(&hit, 0).1;
        let hstart = span(&hit, 0).0;
        if skip.match_at(&clean[hend..end], 0).is_some() { continue; }
        let mut opening = rfind_ch(&clean, '{', start, hstart).map_or(-1, |p| p as isize);
        while opening >= 0 && close(&clean, opening, &cs("{"), &cs("}")).unwrap() < hstart as isize {
            opening = rfind_ch(&clean, '{', start, opening as usize).map_or(-1, |p| p as isize);
        }
        let stop = if opening >= 0 { close(&clean, opening, &cs("{"), &cs("}")).unwrap() } else { end as isize };
        // `stop` is -1 only for an unclosed block, which the loop above excludes
        let stop = stop as usize;
        let indent = grp(&clean, &hit, 1).unwrap();
        let follow = rx(&[&cs("^"), &escape(indent), &cs(r"(?:case\b|default\b)")], MULTILINE);
        let following = follow.search(&clean[..stop], hend);
        let arm_end = following.as_ref().map_or(stop, |f| f[0].unwrap());
        let arm = &clean[hend..arm_end];
        let value = int0(grp(&clean, &hit, 2).unwrap()).ok()?;
        let mut repeated = false;
        for m in nums.find_all(arm) {
            if int0(grp(arm, &m, 1).unwrap()).ok()? == value {
                // equal as Python ints (both within 128 bits, or both beyond: kept apart by the caller's domain)
                if value.is_none() { return None; }
                repeated = true;
                break;
            }
        }
        if !repeated && switch.search(arm, 0).is_none() { continue; }
        let inner = join(&[indent, &cs("    ")]);
        result.push(join(&[&source[..hend], &inner, &cs(EMPTY), &cs("\n"), &source[hend..]]));
        if result.len() == LIMIT { break; }
    }
    Some(result)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    Some(rewrites(source, name)?.into_iter().map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "case_head_empty_loop.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        "case_head_empty_loop.rewrites" => {
            Some(rewrites(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |t| s(t))))
        }
        _ => None,
    }
}
