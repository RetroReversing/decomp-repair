//! consumed_value_reuse.py: `X = E;` where `E` reads a local `Y` of `X`'s type that dies there, written back into `Y`.
//! Complete for every argument (no keep-Python domain); `None` only where Python would raise (never for valid indexes).
use super::c_scan::{close, enclosing_block, header_before};
use super::guarded_loop_for::written_before_read;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::{grp, rstrip, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "consumed_value_reuse";
const LIMIT: usize = 12;
const TYPE: &str = r"(?:unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int)|[su](?:8|16|32)|char|short|int|f32|f64|float|double)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_uses(clean, name, low, high)`: spans of `name` (not a member) in `clean[low:high]`.
fn uses(clean: &[char], name: &[char], low: usize, high: usize) -> Vec<(usize, usize)> {
    let high = high.min(clean.len());
    let low = low.min(high);
    let pat = re(&format!(r"(?<![\w.]){}\b", esc(name)));
    pat.find_all(&clean[low..high])
        .into_iter()
        .filter(|m| !rstrip(&clean[..low + m[0].unwrap()]).ends_with(&['-', '>']))
        .map(|m| (low + m[0].unwrap(), low + m[1].unwrap()))
        .collect()
}

type Site = Vec<(usize, usize, Text)>;

fn sites(clean: &[char], opening: usize, end: usize) -> Option<Vec<Site>> {
    let low = opening + 1;
    let decl = re(&format!(r"(?<![\w.])({TYPE})\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;"));
    let ident = re(IDENT);
    let ws = re(r"\s+");
    let mut types: Vec<(Text, Text)> = vec![];
    for d in finditer(&decl, clean, low, end) {
        let names = grp(clean, &d, 2).unwrap();
        let ty = sub(&ws, &[' '], grp(clean, &d, 1).unwrap(), 0);
        for m in ident.find_all(names) {
            types.push((names[m[0].unwrap()..m[1].unwrap()].to_vec(), ty.clone()));
        }
    }
    let ty_of = |n: &[char]| types.iter().rev().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let region = slice(clean, low, end);
    if re(r"\b(?:goto|volatile|asm|__asm__)\b").search(region, 0).is_some() {
        return Some(vec![]);
    }
    let assignment = re(&format!(
        r"(?<=[;{{}}])(\s*)({IDENT})\s*=(?!=)([^;{{}}=]*(?:(?:==|!=|<=|>=)[^;{{}}=]*)*);"
    ));
    let loop_header = re(r"^(?:for|while|do)\b");
    let mut out: Vec<Site> = vec![];
    for m in finditer(&assignment, clean, opening, end) {
        let x = grp(clean, &m, 2).unwrap().to_vec();
        let Some(xt) = ty_of(&x) else { continue };
        if re(&format!(r"(?&)\s*{}\b", esc(&x))).search(region, 0).is_some() {
            continue;
        }
        let (start, after) = (m[4].unwrap(), m[1].unwrap());
        let block = enclosing_block(clean, start as isize, low as isize)?;
        if block < 0 {
            continue;
        }
        let stop = close(clean, block, &['{'], &['}'])?;
        if stop < 0 {
            continue;
        }
        let stop = stop as usize;
        let value = grp(clean, &m, 3).unwrap();
        let mut seen: Vec<Text> = vec![];
        for y in ident.find_all(value) {
            let y = value[y[0].unwrap()..y[1].unwrap()].to_vec();
            if seen.contains(&y) {
                continue;
            }
            seen.push(y.clone());
            if y == x || ty_of(&y) != Some(xt.clone()) || re(&format!(r"(?&)\s*{}\b", esc(&y))).search(region, 0).is_some() {
                continue;
            }
            if !uses(clean, &y, after, stop).is_empty() || uses(clean, &x, after, stop).is_empty() {
                continue;
            }
            if !written_before_read(clean, stop, low, end, &y) || !written_before_read(clean, stop, low, end, &x) {
                continue;
            }
            let (mut outer, mut looped) = (block, false);
            while outer >= 0 {
                if loop_header.match_at(&header_before(clean, outer)?, 0).is_some() {
                    looped = true;
                }
                outer = enclosing_block(clean, outer, low as isize)?;
            }
            if looped {
                continue;
            }
            let mut site: Site = vec![(start, start + x.len(), y.clone())];
            site.extend(uses(clean, &x, after, stop).into_iter().map(|(a, b)| (a, b, y.clone())));
            out.push(site);
            break;
        }
    }
    Some(out)
}

fn apply(source: &[char], site: &Site) -> Text {
    let edits: Vec<Edit> = site.iter().map(|(a, b, y)| (*a, *b, y.clone())).collect();
    edit(source, &edits)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let found = sites(&part.clean, part.opening, part.end)?;
    if found.is_empty() {
        return Some(vec![]);
    }
    let mut out: Vec<Text> = vec![];
    if found.len() > 1 {
        let (mut together, mut taken): (Site, Vec<usize>) = (vec![], vec![]);
        for site in &found {
            if !site.iter().any(|(a, _, _)| taken.contains(a)) {
                together.extend(site.iter().cloned());
                taken.extend(site.iter().map(|(a, _, _)| *a));
            }
        }
        out.push(apply(source, &together));
    }
    out.extend(found.iter().map(|s| apply(source, s)));
    let mut uniq: Vec<Text> = vec![];
    for t in out {
        if t != source && !uniq.contains(&t) {
            uniq.push(t);
        }
    }
    uniq.truncate(LIMIT);
    Some(uniq.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "consumed_value_reuse.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
