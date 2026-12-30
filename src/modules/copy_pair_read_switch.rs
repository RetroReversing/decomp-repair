//! copy_pair_read_switch.py: two locals that always hold the same value, a read moved between them.
//! `variants` is complete for every argument the Python accepts.
use super::integer_repair_support::{words, Words};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, span};
use super::{cs, escape};
use std::collections::HashSet;

const FAMILY: &str = "copy_pair_read_switch";
const LIMIT: usize = 600;
const PRODUCT: u128 = 600;
const COMBINE: usize = 6;
type Text = Vec<char>;

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Set,
    Copy,
    Nested,
    Read,
    Other,
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn fullmatch(p: &str, t: &[char]) -> bool {
    re(&format!(r"\A(?:{p})\Z")).search(t, 0).is_some()
}

fn strip(t: &[char]) -> &[char] {
    super::pattern_repairs::lstrip(super::pattern_repairs::rstrip(t))
}

/// `_mentions(clean, start, end, a, b)`.
fn mentions(clean: &[char], words: &Words, start: usize, end: usize, a: &[char], b: &[char]) -> Vec<(usize, Text, Kind)> {
    let region = slice(clean, start, end);
    let (eq, value_rx, step, pre) = (
        re(r"\s*=(?!=)"),
        re(r"\s*=\s*([^;]*);"),
        re(r"\s*(?:[-+*/%&|^]|<<|>>)=|\s*\+\+|\s*--"),
        re(r"(?:\+\+|--|(?&))\s*$"),
    );
    let mut out = vec![];
    // where each stands, looked up: searched for, the body was scanned once for every pair of declared names
    let found = |n: &[char]| {
        let all = words.at.get(n).map_or(&[][..], |v| v.as_slice());
        let in_range = all[all.partition_point(|&i| i < start)..].iter().take_while(|&&i| i + n.len() <= end);
        in_range.filter(|&&i| i == start || !matches!(clean[i - 1], '.' | '>')).map(|&i| (i, n.len())).collect::<Vec<_>>()
    };
    let mut hits = found(a);
    hits.extend(found(b));
    hits.sort_unstable();
    if hits.len() < MENTIONS {
        return out;
    }
    for (at, length) in hits {
        let name = region[at - start..at - start + length].to_vec();
        let other = if name == a { b } else { a };
        let eo = esc(other);
        let rest = &clean[at + name.len()..];
        let kind = if eq.match_at(rest, 0).is_some() {
            let text: Text = match value_rx.match_at(rest, 0) {
                Some(v) => strip(&rest[v[2].unwrap()..v[3].unwrap()]).to_vec(),
                None => vec![],
            };
            if fullmatch(&format!(r"\(?\s*{eo}\s*\)?"), &text) {
                Kind::Copy
            } else if re(&format!(r"\(\s*{eo}\s*=(?!=)")).match_at(&text, 0).is_some() {
                Kind::Nested
            } else {
                Kind::Set
            }
        } else if step.match_at(rest, 0).is_some() || pre.search(&clean[..at], 0).is_some() {
            Kind::Other
        } else {
            Kind::Read
        };
        out.push((at, name, kind));
    }
    out
}

/// `_one_value(clean, mentions)`: the read positions when the pair is one value at every read.
fn one_value(clean: &[char], ms: &[(usize, Text, Kind)]) -> Option<Vec<(usize, Text)>> {
    let barrier = re_m(r"[{}]|\b(?:if|else|goto|return|break|continue|case|default|switch|while|for|do)\b|^\s*\w+\s*:");
    let (mut reads, mut pending, mut skip): (Vec<(usize, Text)>, Option<(usize, Text)>, HashSet<usize>) = (vec![], None, HashSet::new());
    for (index, (at, name, kind)) in ms.iter().enumerate() {
        if skip.contains(&index) {
            continue;
        }
        if *kind == Kind::Other {
            return None;
        }
        if let Some(p) = &pending {
            if *kind != Kind::Copy || *name == p.1 || barrier.search(&clean[p.0..*at], 0).is_some() {
                return None;
            }
            pending = None;
            skip.insert(index + 1);
            continue;
        }
        if *kind == Kind::Nested {
            if index + 1 >= ms.len() || ms[index + 1].1 == *name {
                return None;
            }
            skip.insert(index + 1);
            continue;
        }
        if *kind == Kind::Set {
            pending = Some((*at, name.clone()));
            continue;
        }
        if *kind == Kind::Copy {
            if index == 0 {
                return None;
            }
            skip.insert(index + 1);
            continue;
        }
        if index == 0 {
            return None;
        }
        reads.push((*at, name.clone()));
    }
    if pending.is_none() { Some(reads) } else { None }
}

fn leading_declarations_end(part: &View) -> usize {
    let c = &part.clean;
    let find = |from: usize| (from..c.len()).find(|&i| c[i] == '\n');
    let mut pos = find(part.opening).map_or(0, |i| i + 1);
    let decl = format!(
        r"\s*(?:register\s+|const\s+|volatile\s+|unsigned\s+|signed\s+)*[A-Za-z_]\w*(?:\s*\*+\s*|\s+)[A-Za-z_]\w*(?:\s*\[[^\]]*\])?\s*;\s*"
    );
    while pos < part.end {
        let le = find(pos);
        let line = slice(c, pos, le.unwrap_or(part.end));
        if !strip(line).is_empty() && !fullmatch(&decl, line) {
            return pos;
        }
        pos = le.unwrap_or(part.end) + 1;
    }
    pos
}

/// Fewer mentions of a pair than this leave no read to switch.
const MENTIONS: usize = 4;

type Spans = Vec<(usize, usize, Text)>;

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = slice(&part.clean, part.opening, part.end);
    let decl = re_m(&format!(
        r"^[ \t]*(?:register[ \t]+)?(?P<type>(?:unsigned[ \t]+)?(?:s8|u8|s16|u16|s32|u32|f32|f64|int|float|double))[ \t]+(?P<name>{IDENT})[ \t]*;"
    ));
    let (gt, gn) = (decl.names["type"], decl.names["name"]);
    let mut declared: Vec<(Text, Vec<Text>)> = vec![];
    for hit in finditer(&decl, body, 0, body.len()) {
        let (t, n) = (body[span(&hit, gt).0..span(&hit, gt).1].to_vec(), body[span(&hit, gn).0..span(&hit, gn).1].to_vec());
        match declared.iter_mut().find(|(x, _)| *x == t) {
            Some((_, v)) => v.push(n),
            None => declared.push((t, vec![n])),
        }
    }
    let mut pairs: Vec<(Text, Text, Vec<(usize, Text)>)> = vec![];
    let (decl_end, words) = (leading_declarations_end(&part), words(&part.clean));
    let amp: Vec<Vec<bool>> = declared
        .iter()
        .map(|(_, names)| names.iter().map(|n| re(&format!(r"(?&)\s*(?:{})\b", esc(n))).search(body, 0).is_some()).collect())
        .collect();
    for ((_, names), amp) in declared.iter().zip(&amp) {
        for (i, a) in names.iter().enumerate() {
            for (j, b) in names.iter().enumerate().skip(i + 1) {
                if amp[i] || amp[j] {
                    continue;
                }
                let ms = mentions(&part.clean, &words, decl_end, part.end, a, b);
                if ms.len() < MENTIONS || !ms.iter().any(|m| m.2 == Kind::Read) {
                    continue;
                }
                if let Some(reads) = one_value(&part.clean, &ms) {
                    if !reads.is_empty() {
                        pairs.push((a.clone(), b.clone(), reads));
                    }
                }
            }
        }
    }
    let mut out: Vec<Text> = vec![];
    let mut options: Vec<Vec<Spans>> = vec![];
    for (a, b, reads) in &pairs {
        if reads.len() <= COMBINE {
            let mut choices: Vec<Spans> = vec![];
            let n = reads.len();
            for mask in 0..(1usize << n) {
                // itertools.product((a, b), repeat=n): the first read is the most significant digit
                let mut spans: Spans = vec![];
                for (k, (at, who)) in reads.iter().enumerate() {
                    let pick = if (mask >> (n - 1 - k)) & 1 == 0 { a } else { b };
                    if pick != who {
                        spans.push((*at, at + who.len(), pick.clone()));
                    }
                }
                choices.push(spans);
            }
            options.push(choices);
        } else {
            for (at, who) in reads {
                let other = if who == a { b } else { a };
                out.push(edit(source, &[(*at, at + who.len(), other.clone())]));
            }
        }
    }
    let total = options.iter().fold(1u128, |t, c| t.saturating_mul(c.len() as u128));
    if !options.is_empty() && total <= PRODUCT {
        let mut idx = vec![0usize; options.len()];
        'outer: loop {
            let spans: Spans = idx.iter().enumerate().flat_map(|(k, &i)| options[k][i].clone()).collect();
            if !spans.is_empty() {
                out.push(edit(source, &spans));
            }
            let mut k = options.len();
            loop {
                if k == 0 {
                    break 'outer;
                }
                k -= 1;
                idx[k] += 1;
                if idx[k] < options[k].len() {
                    break;
                }
                idx[k] = 0;
            }
        }
    } else {
        for choices in &options {
            for spans in choices {
                if !spans.is_empty() {
                    out.push(edit(source, spans));
                }
            }
        }
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    seen.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "copy_pair_read_switch.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
