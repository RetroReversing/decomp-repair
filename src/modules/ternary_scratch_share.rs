//! ternary_scratch_share.py: one scratch local for a short difference and for a clamp's result. Complete for every
//! argument; `None` only where Python would raise (never for valid indexes).
use super::c_scan::enclosing_block;
use super::csource::sub_with;
use super::guarded_loop_for::written_before_read;
use super::integer_repair_support::{decl_regex, edit, view, IDENT};
use super::pattern_repairs::{close, finditer, re, slice, slice_from, Edit};
use super::wave3_m_util::{find_ch, grp, rfind_ch, rstrip, strip, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "ternary_scratch_share";
const PAIRS: usize = 4;
const CONDITIONALS: usize = 4;
const LIMIT: usize = 24;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_names(clean, name, low, high)`: spans (absolute) of `name` in `clean[low:high]`, no member access before.
fn names(clean: &[char], name: &[char], low: usize, high: usize) -> Vec<(usize, usize)> {
    let high = high.min(clean.len());
    let low = low.min(high);
    re(&format!(r"(?<![\w.>]){}\b", esc(name)))
        .find_all(&clean[low..high])
        .into_iter()
        .filter(|m| !rstrip(&clean[low..low + m[0].unwrap()]).ends_with(&['-', '>']))
        .map(|m| (low + m[0].unwrap(), low + m[1].unwrap()))
        .collect()
}

type Local = (Text, Text, (usize, usize));

fn locals(clean: &[char], low: usize, end: usize) -> Option<Vec<Local>> {
    let ws = re(r"\s+");
    let mut out = vec![];
    for d in finditer(&decl_regex(), clean, low, end) {
        if enclosing_block(clean, d[0].unwrap() as isize, low as isize)? < 0 {
            out.push((grp(clean, &d, 2).unwrap().to_vec(), sub(&ws, &[' '], grp(clean, &d, 1).unwrap(), 0), (d[0].unwrap(), d[1].unwrap())));
        }
    }
    Some(out)
}

type Pair = ((usize, usize), (usize, usize), (usize, usize));

fn pairs(clean: &[char], low: usize, end: usize, declared: &[Text]) -> Vec<Pair> {
    let pair = re(&format!(r"({IDENT})\s*=(?!=)\s*([^;{{}}]+);\s*({IDENT})\s*=(?!=)\s*([^;{{}}]+);"));
    let hay = &clean[..end.min(clean.len())];
    let assign = re(r"\s*=(?!=)");
    let mut found: Vec<Pair> = vec![];
    let mut position = low;
    while let Some(m) = pair.search_from(hay, position, false) {
        position = m[6].unwrap();
        let (x, y) = (grp(clean, &m, 1).unwrap(), grp(clean, &m, 3).unwrap());
        if !declared.iter().any(|d| d == x) || x == y {
            continue;
        }
        let prefix = rstrip(&clean[low..m[0].unwrap()]);
        let word = re(&format!(r"(?<![\w.>]){}\b", esc(x)));
        if (!prefix.is_empty() && !";{}".contains(*prefix.last().unwrap())) || word.search(grp(clean, &m, 2).unwrap(), 0).is_some() {
            continue;
        }
        let use_text = grp(clean, &m, 4).unwrap();
        let uses = word.find_all(use_text);
        if uses.len() != 1 || re(&format!(r"(?&)\s*{}\b", esc(x))).search(slice(clean, low, end), 0).is_some() {
            continue;
        }
        let writes = names(clean, x, low, end).into_iter().filter(|&(_, e)| assign.match_at(slice_from(clean, e), 0).is_some()).count();
        if writes < 2 || !written_before_read(clean, m[1].unwrap(), low, end, x) {
            continue;
        }
        let first = m[2].unwrap();
        let used = m[8].unwrap() + uses[0][0].unwrap();
        found.push(((first, first + x.len()), (used, used + x.len()), (m[0].unwrap(), m[1].unwrap())));
    }
    found.truncate(PAIRS);
    found
}

fn conditionals(clean: &[char], low: usize, end: usize) -> Vec<(usize, usize)> {
    let inner_group = re(r"\([^()]*\)");
    let assign = re(&format!(r"\s*{IDENT}\s*=(?!=)"));
    let word_end = re(r"[\w\]]\s*$");
    let whole = re(&format!(r"(?:\s*(?:{IDENT}\s*=(?!=)\s*|return\s*)?)\Z"));
    let mut found: Vec<(usize, usize)> = vec![];
    let mut seen: Vec<usize> = vec![];
    let end = end.min(clean.len());
    for (k, &c) in clean[low.min(end)..end].iter().enumerate() {
        if c != '?' {
            continue;
        }
        let at = low + k;
        let rf = |ch: char| rfind_ch(clean, ch, low, at).map_or(-1isize, |p| p as isize);
        let start = (rf(';').max(rf('{')).max(rf('}')) + 1) as usize;
        let Some(stop) = find_ch(clean, ';', at, end) else { continue };
        for (pk, &pc) in clean[start..at].iter().enumerate() {
            if pc != '(' {
                continue;
            }
            let opening = start + pk;
            let closing = match close(clean, opening, '(', ')') {
                Some(p) if p != 0 => p as isize - 1,
                _ => -1,
            };
            if closing < at as isize || closing > stop as isize || seen.contains(&opening) {
                continue;
            }
            let closing = closing as usize;
            let inner = &clean[opening + 1..closing];
            let mut flat = inner.to_vec();
            while inner_group.search(&flat, 0).is_some() {
                flat = sub_with(&inner_group, &flat, |_, m| vec![' '; m[1].unwrap() - m[0].unwrap()]);
            }
            if !flat.contains(&'?') || !flat.contains(&':') || assign.match_at(inner, 0).is_some() {
                continue;
            }
            let before = &clean[start..opening];
            if word_end.search(before, 0).is_some() {
                continue;
            }
            if whole.match_at(before, 0).is_some() && strip(&clean[(closing + 1).min(stop)..stop]).is_empty() {
                continue;
            }
            seen.push(opening);
            found.push((opening, closing));
        }
    }
    found.sort_by_key(|&(a, b)| (b - a, a));
    found.truncate(CONDITIONALS);
    found
}

fn free(clean: &[char], base: &str) -> Text {
    let (mut name, mut k) = (base.to_string(), 2);
    while re(&format!(r"\b{name}\b")).search(clean, 0).is_some() {
        name = format!("{base}{k}");
        k += 1;
    }
    cs(&name)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let (clean, low, end) = (&part.clean, part.opening + 1, part.end);
    let locs = locals(clean, low, end)?;
    if locs.is_empty() {
        return Some(vec![]);
    }
    let kind_of = |n: &[char]| locs.iter().rev().find(|l| l.0 == n).map(|l| l.1.clone()).unwrap();
    let declared: Vec<Text> = locs.iter().map(|l| l.0.clone()).collect();
    let prs = pairs(clean, low, end, &declared);
    let conds = conditionals(clean, low, end);
    if prs.is_empty() || conds.is_empty() {
        return Some(vec![]);
    }
    let unused: Vec<(Text, Text)> = locs.iter().filter(|l| names(clean, &l.0, (l.2).1, end).is_empty()).map(|l| (l.0.clone(), l.1.clone())).collect();
    let mut scratches: Vec<(Text, Text, Option<usize>)> = unused.iter().take(2).map(|(a, b)| (a.clone(), b.clone(), None)).collect();
    if scratches.is_empty() {
        let kind = kind_of(&clean[(prs[0].0).0..(prs[0].0).1]);
        scratches.push((free(clean, "scratch"), kind, Some((locs.last().unwrap().2).1)));
    }
    let mut children: Vec<Text> = vec![];
    for (scratch, kind, insert) in &scratches {
        let declaration: Vec<Edit> = match insert {
            Some(i) => {
                let mut t = cs("\n    ");
                t.extend_from_slice(kind);
                t.push(' ');
                t.extend_from_slice(scratch);
                t.push(';');
                vec![(*i, *i, t)]
            }
            None => vec![],
        };
        let pair_edits = |p: &Pair| -> Vec<Edit> { vec![((p.0).0, (p.0).1, scratch.clone()), ((p.1).0, (p.1).1, scratch.clone())] };
        let cond_edits = |&(o, c): &(usize, usize)| -> Vec<Edit> {
            let mut open = cs("(");
            open.extend_from_slice(scratch);
            open.extend(cs(" = ("));
            vec![(o, o + 1, open), (c, c + 1, cs("))"))]
        };
        for p in &prs {
            for sp in &conds {
                if (p.2).0 <= sp.0 && sp.0 < (p.2).1 {
                    continue;
                }
                let mut e = declaration.clone();
                e.extend(pair_edits(p));
                e.extend(cond_edits(sp));
                children.push(edit(source, &e));
            }
        }
        for p in &prs {
            let mut e = declaration.clone();
            e.extend(pair_edits(p));
            children.push(edit(source, &e));
        }
        for sp in &conds {
            let mut e = declaration.clone();
            e.extend(cond_edits(sp));
            children.push(edit(source, &e));
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for t in children {
        if !uniq.contains(&t) {
            uniq.push(t);
        }
    }
    let mut out: Vec<(String, Text)> = uniq.into_iter().filter(|t| t != source).map(|t| (FAMILY.to_string(), t)).collect();
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ternary_scratch_share.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
