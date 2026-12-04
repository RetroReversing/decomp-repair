//! arm_role_local_merge.py: two locals that hold the same value in different arms of one switch, written as one variable.
//! Every function answers what the Python answers; `variants` is `(source, name)`.
use super::c_scan;
use super::csource::{strip, sub};
use super::integer_repair_support::{address_taken, edit, view, IDENT, INTEGER};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave3_m_util::grp;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "arm_role_local_merge";
const LIMIT: usize = 6;
const LABEL: &str = r"\b(?:case\b[^;{}]*?[^:]:(?!:)|default\s*:)";

/// `_segments(clean, opening, close)`: the top-level case segments of a switch body.
fn segments(clean: &[char], opening: usize, close: isize) -> Vec<(usize, usize)> {
    let endpos = if close < 0 { 0 } else { close as usize };
    let mut labels: Vec<(usize, usize)> = vec![];
    for hit in finditer(&re(LABEL), clean, opening + 1, endpos) {
        let s = hit[0].unwrap();
        if c_scan::enclosing_block(clean, s as isize, opening as isize) == Some(opening as isize) {
            labels.push((s, hit[1].unwrap()));
        }
    }
    let mut out = vec![];
    for (k, l) in labels.iter().enumerate() {
        let hi = labels.get(k + 1).map_or(endpos, |n| n.0);
        out.push((l.1, hi));
    }
    out
}

/// `_first_is_set(clean, lo, hi, v)`.
fn first_is_set(clean: &[char], lo: usize, hi: usize, v: &[char]) -> bool {
    let vt: String = v.iter().collect();
    let region = slice(clean, lo, hi);
    let Some(first) = re(&format!(r"\b{vt}\b")).search(region, 0) else { return true };
    let at = lo + first[0].unwrap();
    if re(r"[;{}:]\s*$").search(slice(clean, 0, at), 0).is_none() {
        return false;
    }
    let Some(set) = re(&format!(r"{vt}\s*=(?!=)\s*([^;]*);")).match_at(slice(clean, at, hi), 0) else { return false };
    let e = grp(slice(clean, at, hi), &set, 1).unwrap();
    re(&format!(r"\b{vt}\b")).search(e, 0).is_none()
}

fn values(clean: &[char], v: &[char], opening: usize, close: usize) -> BTreeSet<Text> {
    let vt: String = v.iter().collect();
    let region = slice(clean, opening, close);
    let ws = re(r"\s+");
    re(&format!(r"(?<![\w.>]){vt}\s*=(?!=)\s*([^;]*);")).find_all(region).iter()
        .map(|m| sub(&ws, strip(grp(region, m, 1).unwrap()), &cs(" ")))
        .collect()
}

/// `variants(source, name)`: one child per mergeable pair of arm-private locals.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|goto)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut results: Vec<(String, Text)> = vec![];
    let scope = slice(clean, part.opening, part.end);
    // dict: later duplicates replace the value, the first insertion keeps the position
    let mut decls: Vec<(Text, (Text, usize, usize))> = vec![];
    for m in re_m(&format!(r"^[ \t]*({INTEGER})\s+({IDENT})\s*;[ \t]*\n?")).find_all(scope) {
        let v = grp(scope, &m, 2).unwrap().to_vec();
        let val = (grp(scope, &m, 1).unwrap().to_vec(), m[0].unwrap(), m[1].unwrap());
        match decls.iter_mut().find(|d| d.0 == v) {
            Some(d) => d.1 = val,
            None => decls.push((v, val)),
        }
    }
    for switch in re(r"\bswitch\s*\(").find_all(scope) {
        let start = part.opening + switch[1].unwrap() - 1;
        let header = c_scan::close(clean, start as isize, &['('], &[')']).unwrap_or(-1);
        if header <= 0 {
            continue;
        }
        let header = header as usize;
        let Some(body) = re(r"\s*\{").match_at(slice(clean, header + 1, part.end), 0) else { continue };
        let opening = header + body[1].unwrap();
        let close = c_scan::close(clean, opening as isize, &['{'], &['}']).unwrap_or(-1);
        if close < 0 {
            continue;
        }
        let segs = segments(clean, opening, close);
        let close = close as usize;
        let ends_re = re(r"\b(?:break|return\b[^;]*)\s*;\s*\}?\s*$");
        let ends: Vec<bool> = segs.iter().map(|s| ends_re.search(slice(clean, s.0, s.1), 0).is_some()).collect();
        let mut where_: Vec<(Text, BTreeSet<usize>)> = vec![];
        for (v, d) in &decls {
            let vt: String = v.iter().collect();
            let uses: Vec<usize> = re(&format!(r"\b{vt}\b")).find_all(scope).iter()
                .map(|m| part.opening + m[0].unwrap())
                .filter(|&u| u + 1 > part.opening + d.2)
                .collect();
            let mut used: BTreeSet<usize> = BTreeSet::new();
            let mut all_in = true;
            for &u in &uses {
                match segs.iter().position(|s| s.0 <= u && u < s.1) {
                    Some(k) => { used.insert(k); }
                    None => all_in = false,
                }
            }
            if !uses.is_empty() && all_in && used.iter().all(|&k| ends[k])
                && used.iter().all(|&k| first_is_set(clean, segs[k].0, segs[k].1, v))
                && !address_taken(part.body(), v)
            {
                where_.push((v.clone(), used));
            }
        }
        // sorted by declaration position (stable)
        let pos = |v: &Text| decls.iter().find(|d| &d.0 == v).unwrap().1 .1;
        where_.sort_by_key(|w| pos(&w.0));
        for i in 0..where_.len() {
            for j in i + 1..where_.len() {
                let (a, wa) = (&where_[i].0, &where_[i].1);
                let (b, wb) = (&where_[j].0, &where_[j].1);
                let da = &decls.iter().find(|d| &d.0 == a).unwrap().1;
                let db = &decls.iter().find(|d| &d.0 == b).unwrap().1;
                if da.0 != db.0 || wa.intersection(wb).next().is_some() {
                    continue;
                }
                let (va, vb) = (values(clean, a, opening, close), values(clean, b, opening, close));
                if va.intersection(&vb).next().is_none() {
                    continue;
                }
                let mut edits: Vec<Edit> = vec![(part.opening + db.1, part.opening + db.2, vec![])];
                let bt: String = b.iter().collect();
                for m in re(&format!(r"\b{bt}\b")).find_all(slice(clean, opening, close)) {
                    edits.push((opening + m[0].unwrap(), opening + m[1].unwrap(), a.clone()));
                }
                let text = edit(source, &edits);
                if !results.iter().any(|r| r.1 == text) {
                    results.push((FAMILY.to_string(), text));
                }
                if results.len() >= LIMIT {
                    return results;
                }
            }
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave7_i_util::answer;
    match name {
        "arm_role_local_merge.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
