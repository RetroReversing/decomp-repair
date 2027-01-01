//! rule_mining.py: rules learnt from matches (the one change between C that missed and C that matched, as a rule).
//! Ported whole: `_tokens`, `_parts`, `_change` (with a port of `difflib.SequenceMatcher(None, a, b, autojunk=False)
//! .get_opcodes()`), `_encode`, `rewrite`, `identifier` (SHA-256), `_pattern` and `rule`.
//! `rule` returns a dict in Python; here `rule_fields` returns its fields and the generator's WRAPPERS flatten the dict the
//! same way. `rewrite` builds the rule with `rules::compile_rule` in Python; this checks the same things `problems` checks
//! for such a site (pattern length, it compiles, no repeated group, not empty, template names are groups) and hands the call
//! back (`Err`, "ni") where Python would raise `ValueError`. A first token character that is a Unicode digit but not a
//! decimal digit (superscripts, circled digits) also hands back, since Python's `str.isdigit` is wider than the tables here.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, slice};
use super::rules::{self, RuleSpec, SiteSpec};
use super::{cs, escape};
use crate::pyre::{Regex, MULTILINE};
use std::collections::HashMap;

type Text = Vec<char>;

const TOKEN: &str = r#""(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|//[^\n]*|/\*[\s\S]*?\*/|0[xX][0-9a-fA-F]+[uUlL]*|\d+(?:\.\d*)?[fFuUlL]*|[A-Za-z_]\w*|->|<<=|>>=|\+\+|--|<<|>>|<=|>=|==|!=|&&|\|\||[-+*/%&|^]=|\S"#;
const TYPES: &[&str] = &["void", "float", "double", "char", "short", "int", "long", "signed", "unsigned", "s8", "s16", "s32", "s64", "u8", "u16", "u32", "u64", "f32", "f64"];
const OTHER_KEYWORDS: &[&str] = &[
    "return", "if", "else", "for", "while", "do", "switch", "case", "default", "break", "continue", "goto", "sizeof", "typedef", "struct",
    "union", "enum", "const", "volatile", "static", "extern", "register", "auto", "inline",
];
const MERGE_GAP: usize = 4;
const MAX_TOKENS: usize = 40;
const MAX_CHILDREN_EACH: usize = 4;
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d*)?)[uUlLfF]*";
const ARCHS: &[&str] = &["mips", "ppc", "x86", "arm"];

fn is_keyword(t: &str) -> bool {
    TYPES.contains(&t) || OTHER_KEYWORDS.contains(&t)
}

/// `_tokens(text)`: the tokens that are not comments.
pub fn tokens(text: &[char]) -> Vec<String> {
    let r = re(TOKEN);
    r.find_all(text)
        .into_iter()
        .map(|m| text[m[0].unwrap()..m[1].unwrap()].iter().collect::<String>())
        .filter(|t| !(t.starts_with("//") || t.starts_with("/*")))
        .collect()
}

/// `_parts(source, name)`: (tokens before the body, the body's tokens), `None` when rules can't rewrite the function.
fn parts(source: &[char], name: &[char]) -> Option<(Vec<String>, Vec<String>)> {
    let part = view(source, name)?;
    Some((tokens(slice(source, 0, part.opening + 1)), tokens(slice(source, part.opening + 1, part.end.saturating_sub(1)))))
}

// ---- difflib ---------------------------------------------------------------------------------------------------------

fn longest_match(a: &[String], b2j: &HashMap<&str, Vec<usize>>, alo: usize, ahi: usize, blo: usize, bhi: usize) -> (usize, usize, usize) {
    let (mut besti, mut bestj, mut bestsize) = (alo, blo, 0usize);
    let mut j2len: HashMap<usize, usize> = HashMap::new();
    for i in alo..ahi {
        let mut newj2len: HashMap<usize, usize> = HashMap::new();
        if let Some(js) = b2j.get(a[i].as_str()) {
            for &j in js {
                if j < blo {
                    continue;
                }
                if j >= bhi {
                    break;
                }
                let k = (if j > 0 { j2len.get(&(j - 1)).copied().unwrap_or(0) } else { 0 }) + 1;
                newj2len.insert(j, k);
                if k > bestsize {
                    besti = i + 1 - k;
                    bestj = j + 1 - k;
                    bestsize = k;
                }
            }
        }
        j2len = newj2len;
    }
    (besti, bestj, bestsize)
}

/// The non-equal opcodes `(a0, a1, b0, b1)` of `SequenceMatcher(None, a, b, autojunk=False).get_opcodes()`.
fn changed_spans(a: &[String], b: &[String]) -> Vec<(usize, usize, usize, usize)> {
    let mut b2j: HashMap<&str, Vec<usize>> = HashMap::new();
    for (j, t) in b.iter().enumerate() {
        b2j.entry(t.as_str()).or_default().push(j);
    }
    let (la, lb) = (a.len(), b.len());
    let mut queue = vec![(0, la, 0, lb)];
    let mut blocks: Vec<(usize, usize, usize)> = vec![];
    while let Some((alo, ahi, blo, bhi)) = queue.pop() {
        let (i, j, k) = longest_match(a, &b2j, alo, ahi, blo, bhi);
        if k > 0 {
            blocks.push((i, j, k));
            if alo < i && blo < j {
                queue.push((alo, i, blo, j));
            }
            if i + k < ahi && j + k < bhi {
                queue.push((i + k, ahi, j + k, bhi));
            }
        }
    }
    blocks.sort();
    let (mut i1, mut j1, mut k1) = (0, 0, 0);
    let mut merged = vec![];
    for (i2, j2, k2) in blocks {
        if i1 + k1 == i2 && j1 + k1 == j2 {
            k1 += k2;
        } else {
            if k1 > 0 {
                merged.push((i1, j1, k1));
            }
            (i1, j1, k1) = (i2, j2, k2);
        }
    }
    if k1 > 0 {
        merged.push((i1, j1, k1));
    }
    merged.push((la, lb, 0));
    let (mut i, mut j) = (0, 0);
    let mut out = vec![];
    for (ai, bj, size) in merged {
        if i < ai || j < bj {
            out.push((i, ai, j, bj));
        }
        (i, j) = (ai + size, bj + size);
    }
    out
}

/// `_change(left, right)`: the one changed span widened to whole statements as (old, new); `None` for no or several.
fn change(left: &[String], right: &[String]) -> Option<(Vec<String>, Vec<String>)> {
    let mut spans: Vec<[usize; 4]> = vec![];
    for (a0, a1, b0, b1) in changed_spans(left, right) {
        if let Some(last) = spans.last_mut() {
            if a0 - last[1] <= MERGE_GAP {
                last[1] = a1;
                last[3] = b1;
                continue;
            }
        }
        spans.push([a0, a1, b0, b1]);
    }
    if spans.len() != 1 {
        return None;
    }
    let [mut a0, mut a1, mut b0, mut b1] = spans[0];
    let boundary = |t: &String| t == ";" || t == "{" || t == "}";
    let back = a0 - left[..a0].iter().enumerate().filter(|(_, t)| boundary(t)).map(|(i, _)| i + 1).max().unwrap_or(0);
    a0 -= back;
    b0 = b0.saturating_sub(back);
    let ends = |t: &String| t.is_empty() || t == ";" || t == "}" || t == ";}";
    if !(a1 > a0 && ends(&left[a1 - 1])) {
        let forward = left[a1..].iter().position(boundary).map_or(left.len() - a1, |i| i + 1);
        a1 += forward;
        b1 += forward;
    }
    let cut = |v: &[String], a: usize, b: usize| if a >= b { vec![] } else { v[a.min(v.len())..b.min(v.len())].to_vec() };
    Some((cut(left, a0, a1), cut(right, b0, b1)))
}

// ---- rewrite -----------------------------------------------------------------------------------------------------------

fn is_slot(t: &str) -> Option<&str> {
    let mut chars = t.chars();
    match chars.next() {
        Some('$') | Some('#') => {}
        _ => return None,
    }
    let rest = chars.as_str();
    // `[$#](\d+)\Z`
    if !rest.is_empty() && rest.chars().all(crate::unicode::isdecimal) { Some(rest) } else { None }
}

fn first_is_digit(t: &str) -> Result<bool, ()> {
    let c = t.chars().next().ok_or(())?;
    if c.is_ascii() {
        return Ok(c.is_ascii_digit());
    }
    if crate::unicode::isdecimal(c) {
        return Ok(true);
    }
    let n = c as u32;
    if matches!(n, 0xB2 | 0xB3 | 0xB9 | 0x2070..=0x209F | 0x2460..=0x2468 | 0x2474..=0x247C | 0x2488..=0x2490 | 0x24EA | 0x24F5..=0x24FD | 0x24FF | 0x2776..=0x2793) {
        return Err(());
    }
    Ok(false)
}

/// `_encode(tokens, slots, add)`: `Ok(None)` is Python's `None`.
fn encode(tokens: &[String], slots: &mut Vec<(String, String)>, add: bool) -> Result<Option<Vec<String>>, ()> {
    let mut out = vec![];
    for token in tokens {
        let number = first_is_digit(token)?;
        let first = token.chars().next().unwrap();
        if number || ((first.is_ascii_alphabetic() || first == '_') && !is_keyword(token)) {
            let found = slots.iter().find(|(t, _)| t == token).map(|(_, s)| s.clone());
            let slot = match found {
                Some(s) => s,
                None => {
                    if !add {
                        if token == "0" || token == "1" {
                            out.push(token.clone());
                            continue;
                        }
                        return Ok(None);
                    }
                    let s = format!("{}{}", if number { '#' } else { '$' }, slots.len());
                    slots.push((token.clone(), s.clone()));
                    s
                }
            };
            out.push(slot);
        } else {
            out.push(token.clone());
        }
    }
    Ok(Some(out))
}

/// `rewrite(before, after, name)`: `Ok(Some((old, new)))`, `Ok(None)` for Python's `None`, `Err` for "keep the Python"
/// (where Python would raise or read a digit the tables here do not know).
pub fn rewrite(before: &[char], after: &[char], name: &[char]) -> Result<Option<(String, String)>, ()> {
    let (first, second) = match (parts(before, name), parts(after, name)) {
        (Some(f), Some(s)) => (f, s),
        _ => return Ok(None),
    };
    if first.0 != second.0 {
        return Ok(None);
    }
    let Some((old, new)) = change(&first.1, &second.1) else { return Ok(None) };
    if old.is_empty() || new.is_empty() || old.len().max(new.len()) > MAX_TOKENS || old == new {
        return Ok(None);
    }
    if old.iter().chain(new.iter()).any(|t| t.starts_with('"') || t.starts_with('\'') || t.starts_with('#')) {
        return Ok(None);
    }
    let mut slots = vec![];
    let encoded = encode(&old, &mut slots, true)?.unwrap();
    let Some(written) = encode(&new, &mut slots, false)? else { return Ok(None) };
    let filler = |t: &str| matches!(t, ";" | "{" | "}" | "(" | ")" | ",");
    let fixed: Vec<&String> = encoded.iter().filter(|t| is_slot(t).is_none() && !filler(t)).collect();
    if fixed.len() < 2 && !fixed.iter().any(|t| TYPES.contains(&t.as_str())) {
        return Ok(None);
    }
    let result = (encoded.join(" "), written.join(" "));
    let spec = spec(&result.0, &result.1)?;
    let made = rules::apply(&spec, before, name, &[], &[]).ok_or(())?;
    if !made.iter().any(|(_, source)| parts(source, name).as_ref() == Some(&second)) {
        return Ok(None);
    }
    Ok(Some(result))
}

// ---- sha256 -------------------------------------------------------------------------------------------------------------

fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
        0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
        0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
        0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    let mut out = [0u8; 32];
    for i in 0..8 {
        out[4 * i..4 * i + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

/// `identifier(old, new)`: `mined_` and the first 12 hex digits of SHA-256 of `old NUL new`.
pub fn identifier(old: &str, new: &str) -> String {
    let digest = sha256(format!("{old}\0{new}").as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("mined_{}", &hex[..12])
}

// ---- the rule -------------------------------------------------------------------------------------------------------------

fn py_split(text: &str) -> Vec<String> {
    text.split(|c: char| crate::scan::py_isspace(c)).filter(|s| !s.is_empty()).map(String::from).collect()
}

/// `_pattern(tokens)`.
pub fn pattern(tokens: &[String]) -> String {
    let mut seen: Vec<String> = vec![];
    let mut out: Vec<String> = vec![];
    let mut word_before = false;
    for token in tokens {
        let slot = is_slot(token);
        let first = token.chars().next().unwrap_or(' ');
        let word = slot.is_some() || crate::unicode::isword(first);
        if !out.is_empty() {
            out.push(if word && word_before { r"\s+".into() } else { r"\s*".into() });
        }
        if let Some(digits) = slot {
            let group = format!("s{digits}");
            if seen.contains(&group) {
                out.push(format!(r"\b(?P={group})\b"));
            } else {
                seen.push(group.clone());
                let body = if token.starts_with('#') { NUMBER } else { r"[A-Za-z_]\w*" };
                out.push(format!(r"\b(?P<{group}>{body})\b"));
            }
        } else if word {
            out.push(format!(r"\b{token}\b"));
        } else {
            out.push(escape(&cs(token)).into_iter().collect());
        }
        word_before = word;
    }
    out.concat()
}

fn template_of(new: &str) -> String {
    new.split_whitespace_py().iter().map(|t| match is_slot(t) {
        Some(d) => format!("{{s{d}}}"),
        None => t.clone(),
    }).collect::<Vec<_>>().join(" ")
}

trait PySplit {
    fn split_whitespace_py(&self) -> Vec<String>;
}
impl PySplit for str {
    fn split_whitespace_py(&self) -> Vec<String> {
        py_split(self)
    }
}

/// The fields of `rule(old, new, archs, description)`'s dict: (id, families, match, replace, archs, description).
pub fn rule_fields(old: &str, new: &str, archs: &[String], description: &str) -> (String, [String; 2], String, String, Vec<String>, String) {
    let key = identifier(old, new);
    let matched = format!(r"(?P<lead>(?:[;{{}}]|^)\s*){}", pattern(&py_split(old)));
    let replace = format!("{{lead}}{}", template_of(new));
    let known = archs.iter().filter(|a| ARCHS.contains(&a.as_str())).cloned().collect();
    (key.clone(), [key.clone(), format!("{key}_one")], matched, replace, known, description.to_string())
}

/// The `RuleSpec` of `rule(old, new)`, checked as `rules.problems` checks it (`Err`: Python would raise `ValueError`).
fn spec(old: &str, new: &str) -> Result<RuleSpec, ()> {
    let (key, _, matched, replace, _, _) = rule_fields(old, new, &[], "");
    if matched.chars().count() > 2000 {
        return Err(());
    }
    let expanded = cs(&rules::expand(&matched));
    let compiled = Regex::new(&expanded, MULTILINE).map_err(|_| ())?;
    if rules::fail_on_repeated_group(&expanded) || compiled.match_at(&[], 0).is_some() {
        return Err(());
    }
    let template = cs(&replace);
    let names = re(r"\{(\w+)(?::(strip))?\}");
    for m in names.find_all(&template) {
        let n: String = template[m[2].unwrap()..m[3].unwrap()].iter().collect();
        if !compiled.names.contains_key(&n) {
            return Err(());
        }
    }
    Ok(RuleSpec {
        gate: vec![],
        condition_without_branch: false,
        sites: vec![SiteSpec { pattern: matched, place: crate::modules::rules::Place::Body, guards: vec![], template, required: false, row_table: None, drop_unused: vec![], declare: None, companion: false, present: false, nearest: None, spare_local: None, unset_local: None, must_vanish: vec![], inline_reads: None, steady: false, substitute: vec![], literals: false, declare_above: None, stage: None, sort: None }],
        prepend: None,
        all_family: cs(&key),
        require_all: false,
        cross: None,
        each: Some((cs(&format!("{key}_one")), 1, MAX_CHILDREN_EACH)),
    })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let st = |x: &str| -> String { text(x).iter().collect() };
    match name {
        "rule_mining.identifier" => Some(s(&cs(&identifier(&st(a[0]), &st(a[1]))))),
        "rule_mining._pattern" => Some(s(&cs(&pattern(&items(a[0]).into_iter().map(st).collect::<Vec<_>>())))),
        "rule_mining._tokens" => Some(list(&tokens(&text(a[0])), |t| s(&cs(t)))),
        "rule_mining.rewrite" => match rewrite(&text(a[0]), &text(a[1]), &text(a[2])) {
            Err(()) => None,
            Ok(None) => Some("none".into()),
            Ok(Some((o, n))) => Some(tuple(&[s(&cs(&o)), s(&cs(&n))])),
        },
        // rule(old, new, archs, description) -> (id, families, match, replace, archs, description)
        "rule_mining.rule" => {
            let archs: Vec<String> = items(a[2]).into_iter().map(st).collect();
            let (id, fam, m, r, ar, d) = rule_fields(&st(a[0]), &st(a[1]), &archs, &st(a[3]));
            Some(tuple(&[
                s(&cs(&id)),
                list(&fam, |f| s(&cs(f))),
                s(&cs(&m)),
                s(&cs(&r)),
                list(&ar, |x| s(&cs(x))),
                s(&cs(&d)),
            ]))
        }
        _ => None,
    }
}
