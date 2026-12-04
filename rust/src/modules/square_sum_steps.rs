//! square_sum_steps.py: a squared distance written as one expression, written back as the in-place steps the source took.
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::scaffold_strip;
use super::cs;
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "square_sum_steps";
const LIMIT: usize = 8;

fn re_statement() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?<![\w.>])({IDENT})[ \t]*=(?!=)[ \t]*([^;{{}}=]+);")))
}

fn re_cast() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\(\s*(?:u32|unsigned\s+int|unsigned)\s*\)\s*"))
}

fn re_square() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?:({IDENT})\s*\*\s*\1)\Z")))
}

fn re_shift() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:0[xX][0-9a-fA-F]+|\d+)\Z"))
}

fn re_control() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:if|else|for|while|do|switch|case|default|goto|return|break|continue)\b|:\s*$"))
}

fn is_shift(text: &[char]) -> bool {
    re_shift().match_at(text, 0).is_some()
}

/// `_strip`: `text` without the parentheses that wrap all of it.
fn paren_strip(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && text.last() == Some(&')') {
        let mut depth: i64 = 0;
        let mut index = 0;
        for (i, &c) in text.iter().enumerate() {
            index = i;
            depth += (c == '(') as i64 - (c == ')') as i64;
            if depth == 0 {
                break;
            }
        }
        if index != text.len() - 1 {
            break;
        }
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    text
}

/// `_top`: `text` cut at `operator` outside every parenthesis.
fn top(text: &[char], operator: &str) -> Vec<Text> {
    let op: Text = operator.chars().collect();
    let (mut depth, mut last, mut index) = (0i64, 0usize, 0usize);
    let mut out = vec![];
    while index < text.len() {
        depth += (text[index] == '(') as i64 - (text[index] == ')') as i64;
        if depth == 0 && text[index..].starts_with(&op) {
            out.push(text[last..index].to_vec());
            index += op.len();
            last = index;
            continue;
        }
        index += 1;
    }
    out.push(text[last..].to_vec());
    out
}

/// `_term`: (squared name, shift) for `((u32) (v * v)) >> k`.
fn term(text: &[char]) -> Option<(Text, Text)> {
    let parts = top(&paren_strip(text), ">>");
    if parts.len() != 2 || !is_shift(strip(&parts[1])) {
        return None;
    }
    let left = paren_strip(&parts[0]);
    let cast = re_cast().match_at(&left, 0)?;
    let inner = paren_strip(&left[cast[1].unwrap()..]);
    let square = re_square().match_at(&inner, 0)?;
    Some((inner[square[2].unwrap()..square[3].unwrap()].to_vec(), strip(&parts[1]).to_vec()))
}

fn declared(clean: &[char], lo: usize, hi: usize, var: &[char], unsigned: bool) -> bool {
    let kinds = if unsigned { r"(?:u32|unsigned\s+int|unsigned)" } else { r"(?:s32|u32|unsigned\s+int|unsigned|int|long)" };
    let v: String = var.iter().collect();
    re(&format!(r"(?m)(?:^|[;{{])[ \t]*{kinds}\s+{v}\s*;")).search(&clean[lo..hi], 0).is_some()
}

fn blocks(clean: &[char], lo: usize, position: usize) -> Vec<usize> {
    let mut opened = vec![];
    for index in lo..position {
        if clean[index] == '{' {
            opened.push(index);
        } else if clean[index] == '}' && !opened.is_empty() {
            opened.pop();
        }
    }
    opened
}

fn straight(clean: &[char], lo: usize, start: usize, stop: usize) -> bool {
    if re_control().search(&clean[start..stop], 0).is_some() {
        return false;
    }
    let before = blocks(clean, lo, start);
    let after = blocks(clean, lo, stop);
    let mut sym: Vec<usize> = before.iter().filter(|b| !after.contains(b)).cloned().collect();
    sym.extend(after.iter().filter(|b| !before.contains(b)).cloned());
    sym.iter().all(|&brace| {
        let head = &clean[lo..brace];
        let mut end = head.len();
        while end > 0 && crate::scan::py_isspace(head[end - 1]) {
            end -= 1;
        }
        end == 0 || matches!(head[end - 1], '{' | '}' | ';')
    })
}

type Hit = Vec<Option<usize>>;

fn statements(clean: &[char], lo: usize, hi: usize) -> Vec<Hit> {
    finditer(re_statement(), clean, lo, hi)
}

fn definition(clean: &[char], lo: usize, hi: usize, var: &[char], statement: &Hit) -> Option<Hit> {
    if !declared(clean, lo, hi, var, false) {
        return None;
    }
    let found: Vec<Hit> = statements(clean, lo, hi).into_iter().filter(|m| group(clean, m, 1) == var).collect();
    let values: Vec<&Hit> = found.iter().filter(|m| !is_shift(strip(group(clean, m, 2)))).collect();
    if values.len() != 1 {
        return None;
    }
    let v = values[0];
    let v_text: String = var.iter().collect();
    if v[1].unwrap() > statement[0].unwrap()
        || re(&format!(r"\b{v_text}\b")).search(group(clean, v, 2), 0).is_some()
        || !straight(clean, lo, v[1].unwrap(), statement[0].unwrap())
    {
        return None;
    }
    Some(v.clone())
}

fn reads(clean: &[char], lo: usize, hi: usize, var: &[char]) -> i64 {
    let v: String = var.iter().collect();
    let region = &clean[lo..hi];
    let declared = finditer(&re(&format!(r"(?m)(?:^|[;{{])[ \t]*(?:\w+\s+)+{v}\s*;")), region, 0, region.len()).len() as i64;
    let assigned = statements(clean, lo, hi).iter().filter(|m| group(clean, m, 1) == var).count() as i64;
    let named = finditer(&re(&format!(r"\b{v}\b")), region, 0, region.len()).len() as i64;
    named - declared - assigned
}

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn children(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    if re(r"\bvolatile\b").search(&clean[lo..hi], 0).is_some() {
        return vec![];
    }
    let mut ranges: Vec<Edit> = vec![];
    let mut sums: Vec<(Vec<Edit>, Option<Vec<Edit>>)> = vec![];
    for statement in statements(clean, lo, hi) {
        let target = group(clean, &statement, 1).to_vec();
        let value = group(clean, &statement, 2).to_vec();
        let (st, en) = (statement[0].unwrap(), statement[1].unwrap());
        if !declared(clean, lo, hi, &target, true) {
            continue;
        }
        let t = term(&value);
        if let Some((sq, sh)) = &t {
            if *sq != target {
                ranges.push((st, en, cs(&format!("{} = {} * {}; {} >>= {};", txt(&target), txt(sq), txt(sq), txt(&target), txt(sh)))));
                continue;
            }
        }
        let terms: Vec<Option<(Text, Text)>> = top(&paren_strip(&value), "+").iter().map(|x| term(x)).collect();
        if terms.len() != 2 || terms.iter().any(|x| x.is_none()) {
            continue;
        }
        let (first, shift) = terms[0].clone().unwrap();
        let (second, other) = terms[1].clone().unwrap();
        let mut distinct = vec![target.clone()];
        for x in [&first, &second] {
            if !distinct.contains(x) {
                distinct.push(x.clone());
            }
        }
        if distinct.len() != 3 {
            continue;
        }
        let Some(_defined) = definition(clean, lo, hi, &second, &statement) else { continue };
        if reads(clean, lo, hi, &second) != 2 {
            continue;
        }
        let tail = format!("{} *= {}; {} += ((u32) {}) >> {};", txt(&second), txt(&second), txt(&target), txt(&second), txt(&other));
        let steps = vec![(
            st,
            en,
            cs(&format!("{} = {} * {}; {} >>= {}; {}", txt(&target), txt(&first), txt(&first), txt(&target), txt(&shift), tail)),
        )];
        let mut folded = None;
        if let Some(held) = definition(clean, lo, hi, &first, &statement) {
            let between = &clean[held[0].unwrap()..st];
            if re(&format!(r"\b{}\b", txt(&target))).search(between, 0).is_none() {
                let literal_flag = statements(clean, lo, hi)
                    .iter()
                    .any(|m| group(clean, m, 1) == first.as_slice() && m[0] != held[0]);
                if reads(clean, lo, hi, &first) == 2 || literal_flag {
                    let value_text = txt(&source[held[4].unwrap()..held[5].unwrap()]);
                    let t = txt(&target);
                    folded = Some(vec![
                        (held[0].unwrap(), held[1].unwrap(), cs(&format!("{t} = {value_text}; {t} *= {t}; {t} >>= {};", txt(&shift)))),
                        (st, en, cs(&tail)),
                    ]);
                }
            }
        }
        sums.push((steps, folded));
    }
    let mut out = vec![];
    for (steps, folded) in sums.iter().take(2) {
        let mut chosen: Vec<&Vec<Edit>> = vec![];
        if let Some(f) = folded {
            chosen.push(f);
        }
        chosen.push(steps);
        for group in chosen {
            if let Some(r) = ranges.first() {
                let mut g = group.clone();
                g.push(r.clone());
                out.push(edit(source, &g));
            }
        }
        let mut chosen: Vec<&Vec<Edit>> = vec![];
        if let Some(f) = folded {
            chosen.push(f);
        }
        chosen.push(steps);
        for group in chosen {
            out.push(edit(source, group));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let opened = scaffold_strip::unfence(source, name);
    let mut out: Vec<(Text, Text)> = vec![];
    let fam = cs(FAMILY);
    let mut bases: Vec<&[char]> = vec![];
    if let Some(o) = &opened {
        bases.push(o);
    }
    bases.push(source);
    for base in bases {
        if base.is_empty() {
            continue;
        }
        for child in children(base, name) {
            let item = (fam.clone(), child);
            if !out.contains(&item) {
                out.push(item);
            }
        }
    }
    out.truncate(LIMIT);
    out
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "square_sum_steps.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
