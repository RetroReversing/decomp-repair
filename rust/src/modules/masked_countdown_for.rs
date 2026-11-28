//! masked_countdown_for.py: m2c's rotated countdown over a narrow counter, written as the `for` loop it came from.
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, finditer, re, re_m, splice};
use crate::pyre::Regex;

type Text = Vec<char>;

const FAMILY: &str = "masked_countdown_for";
const LIMIT: usize = 4;
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

type Edit = (usize, usize, Text);

fn head_regex() -> Regex {
    re(&format!(
        r"(?P<counter>{ID})\s*=\s*(?P<start>{NUM})\s*;\s*if\s*\(\s*(?P<bound>{ID})\s*<\s*(?P=start)U?\s*\)\s*(?P<open>\{{)\s*(?P<copy>{ID})\s*=\s*(?P=start)\s*&\s*(?P<mask>0xFFFF|0xFF)\s*;\s*do\s*(?P<do>\{{)"
    ))
}

fn text_of(clean: &[char], m: &[Option<usize>], g: usize) -> Text {
    clean[m[2 * g].unwrap()..m[2 * g + 1].unwrap()].to_vec()
}

/// `_loop(source, clean, opening, end, hit)`: the edits that turn the loop at `hit` into a `for`.
fn lp(source: &[char], clean: &[char], opening: usize, end: usize, head: &Regex, hit: &[Option<usize>]) -> Option<Vec<Edit>> {
    let g = |n: &str| head.names[n];
    let s = |t: &[char]| -> String { t.iter().collect() };
    let counter = s(&text_of(clean, hit, g("counter")));
    let copy = s(&text_of(clean, hit, g("copy")));
    let bound = s(&text_of(clean, hit, g("bound")));
    let mask = s(&text_of(clean, hit, g("mask")));
    let (open_at, do_at) = (hit[2 * g("open")].unwrap(), hit[2 * g("do")].unwrap());
    let guard_end = close(clean, open_at, '{', '}')?;
    let do_end = close(clean, do_at, '{', '}')?;
    let test = re(&format!(r"\s*while\s*\(\s*{bound}\s*<\s*(?:\(u32\)\s*)?\(\s*{counter}\s*&\s*{mask}\s*\)\s*\)\s*;\s*\}}")).match_at(clean, do_end)?;
    if test[1].unwrap() != guard_end {
        return None;
    }
    let (body_start, body_end) = (hit[2 * g("do") + 1].unwrap(), do_end - 1);
    let region = &clean[body_start..body_end.max(body_start)];
    let last = re(&format!(r"\n[ \t]*{copy}\s*=\s*{counter}\s*&\s*{mask}\s*;[ \t]*(?=\n[ \t]*\Z)")).search(region, 0)?;
    let last_start = last[0].unwrap();
    let inside = &clean[body_start..body_start + last_start];
    let steps = re(&format!(r"\n[ \t]*(?:{counter}\s*-=\s*1|{counter}--|--{counter})\s*;")).find_all(inside);
    if steps.len() != 1 || re(&format!(r"\b{counter}\b")).find_all(inside).len() != 1 {
        return None;
    }
    if re(&format!(
        r"\b(?:{copy}|{bound})\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*(?:{copy}|{bound})\b|\b(?:{copy}|{bound})\s*(?:\+\+|--)|\b(?:continue|break|goto)\b"
    ))
    .search(inside, 0)
    .is_some()
    {
        return None;
    }
    let scope = &clean[opening..end.min(clean.len())];
    let mut declarations: Vec<(String, (usize, usize))> = vec![];
    for local in [&counter, &copy] {
        let found = re(&format!(r"(?<=[;{{}}])\n[ \t]*(?:s32|u32|int|unsigned int)\s+{local}\s*;")).search(scope, 0)?;
        let d = (opening + found[0].unwrap(), opening + found[1].unwrap());
        declarations.push((local.clone(), d));
        let spans = [d, (hit[0].unwrap(), guard_end)];
        for u in re(&format!(r"\b{local}\b")).find_all(scope) {
            let at = opening + u[0].unwrap();
            if !spans.iter().any(|&(a, b)| a <= at && at < b) {
                return None;
            }
        }
    }
    let (a, b) = declarations[0].1;
    let (removed_a, removed_b) = declarations[1].1;
    let kind = if mask == "0xFFFF" { "u16" } else { "u8" };
    let step = &steps[0];
    let mut body: Text = source[body_start..body_start + step[0].unwrap()].to_vec();
    body.extend_from_slice(&source[body_start + step[1].unwrap()..body_start + last_start]);
    let body = sub(&re(&format!(r"\b{copy}\b")), &body, &counter.chars().collect::<Vec<_>>());
    let line = source[..hit[0].unwrap()].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent: String = source[line..hit[0].unwrap()].iter().collect();
    let body = sub(&re_m(r"(?m)^    "), &body, &[]);
    let start_text = s(&text_of(clean, hit, g("start")));
    let mut lp: Text = format!("for ({counter} = {start_text}; {bound} < {counter}; {counter}--) {{").chars().collect();
    lp.extend(body);
    lp.extend(format!("\n{indent}}}").chars());
    let decl = sub(&re(r"(?:unsigned int|s32|u32|int)(?=\s+\w+\s*;\Z)"), &source[a..b], &kind.chars().collect::<Vec<_>>());
    Some(vec![(a, b, decl), (removed_a, removed_b, vec![]), (hit[0].unwrap(), guard_end, lp)])
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[span.0..].iter().position(|&c| c == '{').map(|p| p + span.0) else { return vec![] };
    let head = head_regex();
    let mut loops: Vec<Vec<Edit>> = vec![];
    for hit in finditer(&head, &clean, opening, span.1) {
        if let Some(l) = lp(source, &clean, opening, span.1, &head, &hit) {
            loops.push(l);
        }
    }
    if loops.is_empty() {
        return vec![];
    }
    let mut groups: Vec<Vec<&Vec<Edit>>> = vec![loops.iter().collect()];
    if loops.len() > 1 {
        groups.extend(loops.iter().map(|l| vec![l]));
    }
    let mut out = vec![];
    for group in groups.iter().take(LIMIT) {
        let mut edits: Vec<Edit> = group.iter().flat_map(|l| l.iter().cloned()).collect();
        edits.sort();
        edits.reverse();
        out.push((FAMILY.to_string(), splice(source.to_vec(), &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_countdown_for.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
