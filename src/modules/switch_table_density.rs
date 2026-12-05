//! switch_table_density.py: add empty `case` labels to make a sparse switch dense enough for a jump table.
use super::cs;
use super::csource::{splitlines, strip};
use super::integer_repair_support::view;
use super::pattern_repairs::{digit_value, finditer, group, py_int, re, rstrip};
use super::switch_empty_case::switches;
use std::collections::BTreeMap;

type Text = Vec<char>;
const FAMILY: &str = "switch_table_density";
const RATIO: u128 = 10;
const MAX_ADDED: usize = 64;
const MAX_SPAN: i128 = 8192;
const NUMBER: &str = r"-?(?:0[xX][0-9A-Fa-f]+|\d+)";

fn int0_chars(t: &[char]) -> Option<i128> {
    let (neg, d) = match t.first() {
        Some('-') => (true, &t[1..]),
        Some('+') => (false, &t[1..]),
        _ => (false, t),
    };
    if d.is_empty() {
        return None;
    }
    let v = if d.len() > 1 && d[0] == '0' && (d[1] == 'x' || d[1] == 'X') {
        py_int(d, 16)?
    } else if d.len() > 1 && digit_value(d[0]) == Some(0) && d.iter().any(|&c| digit_value(c) != Some(0)) {
        return None;
    } else {
        py_int(d, 10)?
    };
    Some(if neg { -v } else { v })
}

fn ranges_local(lines: &[&[char]]) -> Option<Vec<(i128, i128)>> {
    let sltiu = re(&format!(r"\bsltiu\s+\$\w+\s*,\s*\$(\w+)\s*,\s*({NUMBER})"));
    let mut found = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(check) = sltiu.search(line, 0) else { continue };
        let reg: String = group(line, &check, 1).iter().collect();
        let bias_re = re(&format!(r"\baddiu\s+\${reg}\s*,\s*\$\w+\s*,\s*({NUMBER})"));
        let mut low = 0i128;
        for before in lines[i.saturating_sub(4)..i].iter().rev() {
            if let Some(b) = bias_re.search(before, 0) {
                low = -int0_chars(group(before, &b, 1))?;
                break;
            }
        }
        found.push((low, int0_chars(group(line, &check, 2))?));
    }
    Some(found)
}

fn tables(asm: &[char]) -> Option<Vec<(i128, i128)>> {
    let lines = splitlines(asm);
    let check_re = re(r"\bsltiu\b");
    let jump_re = re(r"\bjr\s+\$(?!ra\b|31\b)\w+");
    let mut out: Vec<(i128, i128)> = Vec::new();
    for (number, line) in lines.iter().enumerate() {
        if check_re.search(line, 0).is_some()
            && lines[(number + 1).min(lines.len())..(number + 9).min(lines.len())]
                .iter()
                .any(|later| jump_re.search(later, 0).is_some())
        {
            let found = ranges_local(&lines[number.saturating_sub(4)..=number])?;
            for item in found.into_iter().take(1) {
                if !out.contains(&item) {
                    out.push(item);
                }
            }
        }
    }
    Some(out)
}

fn arms(body: &[char]) -> Option<(BTreeMap<i128, isize>, Option<isize>)> {
    let label_re = re(&format!(r"(?<![\w])(?:case\s+({NUMBER})|default)\s*:"));
    let mut values = BTreeMap::new();
    let mut default = None;
    let mut arm: isize = 0;
    let mut end: Option<usize> = None;
    for label in finditer(&label_re, body, 0, body.len()) {
        let l_start = label[0].unwrap();
        if end.is_none() || !strip(&body[end.unwrap()..l_start]).is_empty() {
            arm += 1;
        }
        end = Some(label[1].unwrap());
        if label[2].is_none() {
            default = Some(arm);
        } else {
            values.insert(int0_chars(group(body, &label, 1))?, arm);
        }
    }
    Some((values, default))
}

fn count(values: &BTreeMap<i128, isize>) -> usize {
    let mut total = 0usize;
    let mut run = 0usize;
    let mut previous: Option<(i128, isize)> = None;
    for (&value, &arm) in values {
        let joined = matches!(previous, Some((p, pa)) if p.checked_add(1) == Some(value) && pa == arm);
        run = if joined { run + 1 } else { 1 };
        if run <= 2 {
            total += 1;
        }
        previous = Some((value, arm));
    }
    total
}

fn padding(values: &BTreeMap<i128, isize>, arm: isize, low: i128, size: i128) -> Option<Option<Vec<i128>>> {
    let high = low.checked_add(size)?.checked_sub(1)?;
    if values.is_empty() || size > MAX_SPAN {
        return Some(None);
    }
    let (&min_val, _) = values.first_key_value().unwrap();
    let (&max_val, _) = values.last_key_value().unwrap();
    if min_val < low || max_val > high {
        return Some(None);
    }
    let span = high.abs_diff(low);
    let mut have = values.clone();
    if min_val == low && max_val == high && span <= RATIO * (count(&have) as u128) {
        return Some(None);
    }
    let mut added: Vec<i128> = Vec::new();
    let add = |have: &mut BTreeMap<i128, isize>, added: &mut Vec<i128>, value: i128| {
        let before = count(have);
        have.insert(value, arm);
        if count(have) > before || value == low || value == high {
            added.push(value);
        } else {
            have.remove(&value);
        }
    };
    for end in [low, high] {
        if !have.contains_key(&end) {
            add(&mut have, &mut added, end);
        }
    }
    let used: Vec<i128> = values.keys().copied().collect();
    let mut holes = Vec::new();
    let mut after = Vec::new();
    for w in used.windows(2) {
        let (a, b) = (w[0], w[1]);
        if b.checked_sub(a).is_some_and(|d| d <= 4) {
            let mut v = a + 1;
            while v < b {
                holes.push(v);
                v += 1;
            }
        } else {
            after.push(a + 1);
        }
    }
    let mut spread = Vec::new();
    let mut v = low;
    while v <= high {
        spread.push(v);
        match v.checked_add(2) {
            Some(n) => v = n,
            None => break,
        }
    }
    for pool in [holes, after, spread] {
        for value in pool {
            if span <= RATIO * (count(&have) as u128) {
                break;
            }
            if !have.contains_key(&value) {
                add(&mut have, &mut added, value);
            }
        }
    }
    if span > RATIO * (count(&have) as u128) || added.is_empty() || added.len() > MAX_ADDED {
        return Some(None);
    }
    added.sort();
    Some(Some(added))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let checks = tables(asm)?;
    let Some(part) = (if !checks.is_empty() { view(source, name) } else { None }) else {
        return Some(vec![]);
    };
    let case_re = re(&format!(r"(?<![\w])case\s+({NUMBER})\s*:"));
    let other_case_re = re(r"(?<![\w])case\b");
    let default_re = re(r"(?<![\w])default\s*:");
    let term_re = re(r"(?:\bbreak|\bcontinue|\breturn\b[^;{}]*|\bgoto\s+\w+)\s*;$");
    let mut out: Vec<(String, Text)> = Vec::new();
    for (brace, end, body) in switches(&part.clean, part.opening, part.end) {
        let cases = finditer(&case_re, &body, 0, body.len());
        if cases.len() != finditer(&other_case_re, &body, 0, body.len()).len() {
            continue;
        }
        let (values, default) = arms(&body)?;
        if values.len() < 4 {
            continue;
        }
        let hexed = cases.iter().any(|m| {
            let g = group(&body, m, 1);
            g.windows(2).any(|w| w == ['0', 'x'] || w == ['0', 'X'])
        });
        for &(low, size) in &checks {
            let arm = default.unwrap_or(-1);
            let Some(added) = padding(&values, arm, low, size)? else { continue };
            if added.is_empty() {
                continue;
            }
            let labels: Vec<String> = added
                .into_iter()
                .map(|v| {
                    if hexed && !(-10 < v && v < 10) {
                        if v < 0 {
                            format!("case -{:#x}:", v.unsigned_abs())
                        } else {
                            format!("case {v:#x}:")
                        }
                    } else {
                        format!("case {v}:")
                    }
                })
                .collect();
            let (at, text) = if default.is_some() {
                let d = default_re.search(&body, 0).unwrap();
                (brace + d[0].unwrap(), format!("{} ", labels.join(" ")))
            } else {
                let before = rstrip(&body);
                let left = if term_re.search(before, 0).is_some() { "" } else { "break; " };
                (end, format!("{left}{} break; ", labels.join(" ")))
            };
            let mut next_src = source[..at].to_vec();
            next_src.extend(text.chars());
            next_src.extend_from_slice(&source[at..]);
            let child = (FAMILY.to_string(), next_src);
            if !out.contains(&child) {
                out.push(child);
            }
        }
    }
    out.truncate(4);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_table_density.variants" => {
            let asm = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            Some(variants(&text(a[0]), &text(a[1]), &asm).map_or("ni".into(), |v| {
                list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))
            }))
        }
        _ => None,
    }
}
