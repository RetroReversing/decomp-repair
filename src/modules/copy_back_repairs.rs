//! copy_back_repairs.py: a second set of a local: fold its two-step computation into one, and copy it back from a copy of it.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::wave5_l_util::*;
use super::cs;

const FAMILY: &str = "copy_back_set";
const LIMIT: usize = 24;
const KEYWORDS: [&str; 7] = ["return", "goto", "case", "default", "break", "continue", "sizeof"];

type M = Vec<Option<usize>>;

/// `_pure(value)`: no call, assignment or increment.
fn pure(value: &[char]) -> bool {
    let calls = finditer(&re(&format!(r"\b({IDENT})\s*\(")), value, 0, value.len());
    let has_call = calls.iter().any(|m| group(value, m, 1) != cs("sizeof").as_slice());
    !has_call && re(r"\+\+|--|(?<![=!<>])=(?!=)").search(value, 0).is_none()
}

/// `_locals(part)`: names of the plain one-per-line declarations.
fn locals(part: &View) -> Vec<Text> {
    let body = &part.clean[part.opening + 1..part.end];
    let r = re_m(&format!(r"^\s*(?:register\s+)?[A-Za-z_][\w ]*?[\s*]({IDENT})\s*;"));
    let mut out: Vec<Text> = vec![];
    for m in finditer(&r, body, 0, body.len()) {
        let n = group(body, &m, 1).to_vec();
        let s: String = n.iter().collect();
        if !KEYWORDS.contains(&s.as_str()) && !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

fn copies(part: &View, names: &[Text]) -> Vec<M> {
    let r = re(&format!(r"(?<=[;{{}}:])(\s*)({IDENT})\s*=(?!=)\s*({IDENT})\s*;"));
    finditer(&r, &part.clean, part.opening + 1, part.end)
        .into_iter()
        .filter(|h| {
            let (d, s) = (group(&part.clean, h, 2), group(&part.clean, h, 3));
            names.iter().any(|n| n == d) && names.iter().any(|n| n == s) && d != s
        })
        .collect()
}

fn back(part: &View, hit: &M) -> (usize, usize, Text) {
    let e = span(hit, 0).1;
    let pad = group(&part.clean, hit, 1);
    let mut t: Text = if pad.is_empty() { vec!['\n'] } else { pad.to_vec() };
    t.extend_from_slice(group(&part.clean, hit, 3));
    t.extend(cs(" = "));
    t.extend_from_slice(group(&part.clean, hit, 2));
    t.push(';');
    (e, e, t)
}

/// `_folds(part, names)`: (start, end, replacement, local) for each `X = E; X = R(X);` pair that reads X once in R.
fn folds(part: &View, names: &[Text]) -> Vec<(usize, usize, Text, Text)> {
    let clean = &part.clean;
    let set = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=(?!=)\s*([^;{{}}]+);"));
    let sets: Vec<M> = finditer(&set, clean, part.opening + 1, part.end)
        .into_iter()
        .filter(|h| names.iter().any(|n| n == group(clean, h, 1)))
        .collect();
    let mut out = vec![];
    for w in sets.windows(2) {
        let (first, second) = (&w[0], &w[1]);
        let local = group(clean, first, 1).to_vec();
        let word = re(&format!(r"(?<![\w.>]){}\b", esc(&local)));
        if group(clean, second, 1) != local.as_slice() || !strip(&clean[span(first, 0).1..span(second, 0).0]).is_empty() {
            continue;
        }
        let (fv, sv) = (group(clean, first, 2), group(clean, second, 2));
        if word.search(fv, 0).is_some() || finditer(&word, sv, 0, sv.len()).len() != 1 || !pure(fv) {
            continue;
        }
        let at = span(second, 2).0;
        let seg = &clean[at..span(second, 2).1];
        let use_ = word.search(seg, 0).unwrap();
        let (us, ue) = (use_[0].unwrap(), use_[1].unwrap());
        let value = strip(&part.source[span(first, 2).0..span(first, 2).1]);
        let mut rep: Text = part.source[at..at + us].to_vec();
        rep.push('(');
        rep.extend_from_slice(value);
        rep.push(')');
        rep.extend_from_slice(&part.source[at + ue..span(second, 2).1]);
        let mut t = local.clone();
        t.extend(cs(" = "));
        t.extend(rep);
        t.push(';');
        out.push((span(first, 1).0, span(second, 0).1, t, local));
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(&part.clean[part.opening..part.end], 0).is_some() {
        return vec![];
    }
    let names = locals(&part);
    let cps = copies(&part, &names);
    let mut result: Vec<(String, Text)> = vec![];
    let mut add = |edits: Vec<(usize, usize, Text)>, result: &mut Vec<(String, Text)>| {
        let text = edit(source, &edits);
        let item = (FAMILY.to_string(), text);
        if item.1 != source && !result.contains(&item) && result.len() < LIMIT {
            result.push(item);
        }
    };
    for (start, end, rep, local) in folds(&part, &names) {
        let fold = (start, end, rep);
        let later: Vec<&M> = cps.iter().filter(|h| group(&part.clean, h, 3) == local.as_slice() && span(h, 0).0 > end).collect();
        if let Some(l) = later.first() {
            add(vec![fold.clone(), back(&part, l)], &mut result);
        }
        add(vec![fold], &mut result);
    }
    let mut seen: Vec<(Text, Text)> = vec![];
    for h in &cps {
        let key = (group(&part.clean, h, 2).to_vec(), group(&part.clean, h, 3).to_vec());
        if !seen.contains(&key) {
            seen.push(key);
            add(vec![back(&part, h)], &mut result);
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "copy_back_repairs.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
