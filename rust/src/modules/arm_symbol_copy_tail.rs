//! arm_symbol_copy_tail.py: a copy m2c made once after an `if`/`else`, through a pointer each arm aimed at a symbol,
//! written in every arm. `None` (keep the Python) where Python's `int(count, 0)` of an array member count raises
//! (a decimal count with a leading zero), a count does not fit an `i128`, or `statements` would raise.
use super::arm_block_support::statements;
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, group, re, re_m, rstrip, slice};
use super::escape;
use std::collections::HashMap;

type Text = Vec<char>;

const FAMILY: &str = "arm_symbol_copy_tail";
const LIMIT: usize = 4;
const ID: &str = r"[A-Za-z_]\w*";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn cs(s: &str) -> Text {
    s.chars().collect()
}

fn setting_re() -> crate::pyre::Regex {
    re(&format!(r"\A(?:({ID})\s*=\s*(&\s*)?({ID})\s*;)\Z"))
}

/// `_blocks(clean, at)`: ((then open, then close), (else open, else close)) of the braced two-arm `if` at `at`.
fn blocks(clean: &[char], at: usize) -> Option<Vec<(usize, usize)>> {
    let paren = (at..clean.len()).find(|&i| clean[i] == '(')?;
    let condition = close(clean, paren, '(', ')').filter(|&c| c != 0)?;
    let mut found = vec![];
    let mut position = condition;
    for part in 0..2 {
        if part > 0 {
            let other = re(r"\s*else\b").match_at(clean, position)?;
            position = other[1].unwrap();
        }
        let opening = re(r"\s*\{").match_at(clean, position)?;
        let open = opening[1].unwrap() - 1;
        position = close(clean, open, '{', '}').filter(|&c| c != 0)?;
        found.push((open, position - 1));
    }
    Some(found)
}

fn size_of(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    Some(match s.as_str() {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "int" | "f32" | "float" => 4,
        _ => return None,
    })
}

/// `int(count, 0)` of `0[xX]hex+` or `\d+`; `None` where Python raises or the value is huge.
fn count_value(c: &[char]) -> Option<i128> {
    if !c.iter().all(|x| x.is_ascii_alphanumeric()) {
        return None;
    }
    if c.len() > 2 && c[0] == '0' && (c[1] == 'x' || c[1] == 'X') {
        let mut v: i128 = 0;
        for &d in &c[2..] {
            v = v.checked_mul(16)?.checked_add(d.to_digit(16)? as i128)?;
        }
        return Some(v);
    }
    let mut v: i128 = 0;
    for &d in c {
        v = v.checked_mul(10)?.checked_add(d.to_digit(10)? as i128)?;
    }
    if c.len() > 1 && c[0] == '0' && v != 0 {
        return None;
    }
    Some(v)
}

type Members = HashMap<Text, (i128, Text)>;

/// `_members(source, record)`: outer `None`: keep the Python.
fn members(source: &[char], record: &[char]) -> Option<Members> {
    let clean = blank(source);
    let Some(found) = re(&format!(r"typedef\s+struct\s*(?:{ID}\s*)?\{{([^{{}}]*)\}}\s*{}\s*;", esc(record))).search(&clean, 0) else {
        return Some(HashMap::new());
    };
    let body = clean[found[2].unwrap()..found[3].unwrap()].to_vec();
    let member_re = re(&format!(
        r"((?:(?:unsigned|signed|struct)\s+)?{ID})\s*(\**)\s*({ID})\s*(?:\[\s*(0[xX][0-9a-fA-F]+|\d+)\s*\])?$"
    ));
    let mut offset: i128 = 0;
    let mut out: Members = HashMap::new();
    for declaration in body.split(|&c| c == ';') {
        let d = strip(declaration);
        if d.is_empty() {
            continue;
        }
        let m = member_re.match_at(d, 0);
        let size = match &m {
            Some(m) if m[5].unwrap() > m[4].unwrap() => Some(4),
            Some(m) => size_of(group(d, m, 1)),
            None => None,
        };
        let Some(size) = size else { break };
        let m = m.unwrap();
        offset = (offset + size - 1) / size * size;
        let count = if m[8].is_some() { Some(group(d, &m, 4)) } else { None };
        if count.is_none() {
            let mut kind = group(d, &m, 1).to_vec();
            let star = group(d, &m, 2);
            if !star.is_empty() {
                kind.push(' ');
                kind.extend_from_slice(star);
            }
            out.insert(group(d, &m, 3).to_vec(), (offset, kind));
        }
        let n = match count {
            Some(c) => count_value(c)?,
            None => 1,
        };
        offset = offset.checked_add(size.checked_mul(n)?)?;
    }
    Some(out)
}

/// `_substituted(source, text, settings, casts)`: outer `None`: keep the Python.
fn substituted(source: &[char], text: &[char], settings: &[(Text, (bool, Text))], casts: bool) -> Option<Text> {
    let macro_ = re_m(r"^\s*#\s*define\s+M2C_FIELD\b").search(source, 0).is_some();
    let mut text = text.to_vec();
    for (variable, (address, symbol)) in settings {
        let mut value: Text = vec![];
        if *address {
            value.extend(cs("(&"));
            value.extend_from_slice(symbol);
            value.push(')');
        } else {
            value.extend_from_slice(symbol);
        }
        if *address && casts {
            let pattern = re(&format!(r"\(\s*\(\s*({ID})\s*\*\s*\)\s*{}\s*\)\s*->\s*({ID})", esc(variable)));
            let mut out: Text = vec![];
            let mut at = 0;
            for m in pattern.find_all(&text) {
                out.extend_from_slice(&text[at..m[0].unwrap()]);
                let record = group(&text, &m, 1);
                let member = group(&text, &m, 2);
                let table = members(source, record)?;
                match table.get(member) {
                    None => out.extend_from_slice(&text[m[0].unwrap()..m[1].unwrap()]),
                    Some((offset, kind)) => {
                        let v: String = value.iter().collect();
                        let k: String = kind.iter().collect();
                        let piece = if macro_ {
                            format!("M2C_FIELD({v}, {k} *, {offset:#x})")
                        } else {
                            format!("(*({k} *) ((signed char *) {v} + {offset:#x}))")
                        };
                        out.extend(cs(&piece));
                    }
                }
                at = m[1].unwrap();
            }
            out.extend_from_slice(&text[at..]);
            text = out;
        }
        let pattern = re(&format!(r"(?<![\w.])(?<!->){}\b", esc(variable)));
        let mut out: Text = vec![];
        let mut at = 0;
        for m in pattern.find_all(&text) {
            out.extend_from_slice(&text[at..m[0].unwrap()]);
            out.extend_from_slice(&value);
            at = m[1].unwrap();
        }
        out.extend_from_slice(&text[at..]);
        text = out;
    }
    Some(text)
}

type Settings = (Vec<(Text, (bool, Text))>, Vec<(usize, usize)>);

/// `_settings(clean, block)`: outer `None`: `statements` raises.
fn settings(clean: &[char], block: (usize, usize)) -> Option<Settings> {
    let mut found: Vec<(Text, (bool, Text))> = vec![];
    let mut spans = vec![];
    let setting = setting_re();
    for &(start, end) in statements(clean, block.0 as isize + 1, block.1 as isize)?.iter().rev() {
        let region = slice(clean, start, end);
        let Some(m) = setting.match_at(region, 0) else { break };
        let v = group(region, &m, 1).to_vec();
        if found.iter().any(|(f, _)| *f == v) {
            break;
        }
        found.push((v, (m[4].is_some(), group(region, &m, 3).to_vec())));
        spans.push((start, end));
    }
    Some((found, spans))
}

fn lookup<'a>(s: &'a Settings, v: &[char]) -> Option<&'a (bool, Text)> {
    s.0.iter().find(|(n, _)| n == v).map(|(_, x)| x)
}

/// `variants(source, name)`: `None` to keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    if slice(&clean, opening, span.1).contains(&'#') {
        return Some(vec![]);
    }
    let mut out: Vec<(String, Text)> = vec![];
    let if_re = re(r"\bif\s*\(");
    for hit in super::pattern_repairs::finditer(&if_re, &clean, opening, span.1) {
        let Some(bl) = blocks(&clean, hit[0].unwrap()) else { continue };
        let first = settings(&clean, bl[0])?;
        let second = settings(&clean, bl[1])?;
        let shared: Vec<Text> = first.0.iter().filter(|(v, _)| lookup(&second, v).is_some()).map(|(v, _)| v.clone()).collect();
        if shared.is_empty() || !shared.iter().any(|v| lookup(&first, v).unwrap().0 && lookup(&second, v).unwrap().0) {
            continue;
        }
        if shared.iter().any(|v| lookup(&first, v).unwrap().0 != lookup(&second, v).unwrap().0) {
            continue;
        }
        let end = bl[1].1 + 1;
        let mut tail: Vec<(usize, usize)> = vec![];
        let stop_re = re(&format!(r"(?:return|goto|break|continue|if|for|while|do|switch)\b|(?:case\b[^:;]*|{ID}\s*):(?!:)"));
        for (start, stop) in statements(&clean, end as isize, span.1 as isize)? {
            let text = slice(&clean, start, stop);
            if text.contains(&'{') || text.contains(&'}') || stop_re.match_at(text, 0).is_some() {
                break;
            }
            tail.push((start, stop));
        }
        let reads: Vec<usize> = tail
            .iter()
            .enumerate()
            .filter(|(_, &(a, b))| shared.iter().any(|v| re(&format!(r"\b{}\b", esc(v))).search(slice(&clean, a, b), 0).is_some()))
            .map(|(i, _)| i)
            .collect();
        if reads.is_empty() {
            continue;
        }
        tail.truncate(reads[reads.len() - 1] + 1);
        let body = slice(&clean, tail[0].0, tail[tail.len() - 1].1);
        let rest = slice(&clean, tail[0].1, tail[tail.len() - 1].1);
        let mut usable = true;
        for variable in &shared {
            let counter = re(&format!(r"(?<![\w.])(?<!->){}\b", esc(variable)));
            let inside = counter.find_all(body).len();
            let total = counter.find_all(slice(&clean, opening, span.1)).len();
            let v = esc(variable);
            let changed = re(&format!(r"\b{v}\s*(?:[-+*/|&^]?=(?!=)|\+\+|--)|(?:\+\+|--|[(,=]\s*&)\s*{v}\b")).search(body, 0).is_some();
            if inside == 0 || changed || total != inside + 3 {
                usable = false;
            }
            if !lookup(&first, variable).unwrap().0 && re(&format!(r"\b{v}\b")).search(rest, 0).is_some() {
                usable = false;
            }
        }
        if !usable {
            continue;
        }
        let text = source[tail[0].0..tail[tail.len() - 1].1].to_vec();
        for casts in [true, false] {
            let lead = rstrip(&source[..tail[0].0]).len();
            let mut edits: Vec<(usize, usize, Text)> = vec![(lead, tail[tail.len() - 1].1, vec![])];
            for (block, st) in [(bl[0], &first), (bl[1], &second)] {
                let chosen: Vec<(Text, (bool, Text))> = shared.iter().map(|v| (v.clone(), lookup(st, v).unwrap().clone())).collect();
                for &(a, b) in &st.1 {
                    let m = setting_re().match_at(slice(&clean, a, b), 0).unwrap();
                    let v = group(slice(&clean, a, b), &m, 1);
                    if chosen.iter().any(|(c, _)| c == v) {
                        edits.push((rstrip(&source[..a]).len(), b, vec![]));
                    }
                }
                let copy = substituted(source, &text, &chosen, casts)?;
                let mut ins = cs("    ");
                for c in copy {
                    ins.push(c);
                    if c == '\n' {
                        ins.extend(cs("    "));
                    }
                }
                ins.push('\n');
                ins.extend(cs("    "));
                edits.push((block.1, block.1, ins));
            }
            edits.sort();
            edits.reverse();
            let mut child = source.to_vec();
            for (a, b, new) in edits {
                let (ha, tb) = (a.min(child.len()), b.min(child.len()));
                child = [&child[..ha], &new[..], &child[tb..]].concat();
            }
            if out.iter().all(|(_, o)| *o != child) {
                out.push((FAMILY.to_string(), child));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_symbol_copy_tail.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
