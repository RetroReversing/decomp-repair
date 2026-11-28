//! coincident_constant_local.py: lift a constant stored into one member after earlier stores into other members.
//! Returns `None`/`"ni"` when an integer literal overflows `i128` or exceeds Python's 4300-digit decimal limit.
use super::csource::{blank, find};
use super::pattern_repairs::{close, group, py_int, re, slice};
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
const FAMILY: &str = "coincident_constant_local";
const LIMIT: usize = 24;

struct Hit {
    head: Text,
    member: Text,
    val_text: Text,
    tail: Text,
    value: i128,
}

fn parse_store_int(val: &[char]) -> Option<i128> {
    let body = if val.first() == Some(&'-') { &val[1..] } else { val };
    let is_hex = body.len() >= 2 && body[0] == '0' && (body[1] == 'x' || body[1] == 'X');
    if !is_hex && body.len() > 4300 {
        return None;
    }
    py_int(val, if is_hex { 16 } else { 10 })
}

fn collect_runs(cleaned: &[&[char]], lines: &[&[char]], first: usize, last: usize) -> Option<Vec<Vec<(usize, Hit)>>> {
    let store_re = re(r"(?P<head>[ \t]*[^=;{}?]*?(?:\.|->)(?P<member>[A-Za-z_]\w*)[ \t]*=[ \t]*)(?P<value>-?(?:0[xX][0-9A-Fa-f]+|[1-9]\d*))(?P<tail>[ \t]*;[ \t]*)$");
    let break_re = re(r"[{}]|\breturn\b|\bgoto\b|^[ \t]*(?:case\b[^:]*|default|[A-Za-z_]\w*)[ \t]*:(?!:)");
    let mut runs = vec![];
    let mut run = vec![];
    for index in (first + 1)..last {
        if break_re.search(cleaned[index], 0).is_some() {
            runs.push(std::mem::take(&mut run));
            continue;
        }
        if store_re.match_at(cleaned[index], 0).is_some() {
            if let Some(hit) = store_re.match_at(lines[index], 0) {
                let val_text = group(lines[index], &hit, 3).to_vec();
                let value = parse_store_int(&val_text)?;
                run.push((
                    index,
                    Hit {
                        head: group(lines[index], &hit, 1).to_vec(),
                        member: group(lines[index], &hit, 2).to_vec(),
                        val_text,
                        tail: group(lines[index], &hit, 4).to_vec(),
                        value,
                    },
                ));
            }
        }
    }
    runs.push(run);
    Some(runs)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(op) = slice(&clean, span.0, span.1).iter().position(|&c| c == '{') else {
        return Some(vec![]);
    };
    let opening = span.0 + op;
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    let lines: Vec<&[char]> = source.split(|&c| c == '\n').collect();
    let cleaned: Vec<&[char]> = clean.split(|&c| c == '\n').collect();
    let first = source[..opening].iter().filter(|&&c| c == '\n').count();
    let last = source[..end - 1].iter().filter(|&&c| c == '\n').count();
    let runs = collect_runs(&cleaned, &lines, first, last)?;

    let mut found: Vec<(usize, isize, usize, Hit)> = vec![];
    for run in runs {
        let mut count: BTreeMap<(i128, Text), usize> = BTreeMap::new();
        for (_, hit) in &run {
            let key = (hit.value, hit.member.clone());
            *count.entry(key).or_insert(0) += 1;
        }
        let mut members: BTreeMap<i128, BTreeSet<Text>> = BTreeMap::new();
        let mut seen: BTreeSet<(i128, Text)> = BTreeSet::new();
        let mut stored: BTreeMap<i128, usize> = BTreeMap::new();
        for (index, hit) in run {
            let value = hit.value;
            let member = hit.member.clone();
            let earlier = members.entry(value).or_default();
            if !earlier.is_empty() && !earlier.contains(&member) && !seen.contains(&(value, member.clone())) {
                let c = count[&(value, member.clone())];
                let st = stored[&value] as isize;
                found.push((c, -st, index, hit));
            }
            seen.insert((value, member.clone()));
            earlier.insert(member);
            *stored.entry(value).or_insert(0) += 1;
        }
    }

    found.sort_by_key(|item| (item.0, item.1, item.2));
    found.truncate(LIMIT);

    let mut result = vec![];
    for (_, _, index, hit) in found {
        let local = format!("wide_{}{:x}", if hit.value < 0 { "m" } else { "" }, hit.value.unsigned_abs());
        if re(&format!(r"\b{local}\b")).search(source, 0).is_some() {
            continue;
        }
        let indent: Text = lines[index].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut edited: Vec<Text> = lines.iter().map(|l| l.to_vec()).collect();
        let mut line = indent;
        line.extend(local.chars());
        line.extend(" = ".chars());
        line.extend_from_slice(&hit.val_text);
        line.extend(";\n".chars());
        line.extend_from_slice(&hit.head);
        line.extend(local.chars());
        line.extend_from_slice(&hit.tail);
        edited[index] = line;
        edited[first].extend(format!("\n  s32 {local};").chars());
        result.push((cs(FAMILY), edited.join(&'\n')));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "coincident_constant_local.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            Some(
                variants(&text(a[0]), &text(a[1]))
                    .map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
            )
        }
        _ => None,
    }
}
