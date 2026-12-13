//! untouched_slot_passthrough.py: an argument register the target leaves alone before one call of several: the caller's
//! own parameter, passed on there. Public: [`variants`] (`None`: the Python raises, e.g. a call whose argument register
//! is no `$a0`-`$a3`, an `int` literal beyond 128 bits, `target_call_arity_repairs::calls` left to Python, or the route
//! search runs out of its graph).
use super::csource::blank;
use super::integer_repair_support::{calls, edit, split_args, view, View};
use super::passthrough_argument_repairs::entry_arguments_reach_site;
use super::pattern_repairs::{close, group, re, re_m, rstrip, slice, Edit};
use super::target_call_arity_repairs as arity;
use super::untouched_argument_parameter::{definition, header_counts, param_name, params};
use super::wave3_m_util::strip;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "untouched_slot_passthrough";
const LIMIT: usize = 6;
const ARGREG: [&str; 4] = ["a0", "a1", "a2", "a3"];
const POINTER_LITERAL: &str = r"\(\s*[A-Za-z_][\w ]*\*+\s*\)\s*(-?(?:0[xX][0-9A-Fa-f]+|\d+))";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn has(t: &[char], needle: &str) -> bool {
    super::pattern_repairs::contains(t, needle)
}

fn argreg_index(r: &[char]) -> Option<usize> {
    ARGREG.iter().position(|a| cs(a) == r)
}

/// `_assigned(body, name)`.
fn assigned(body: &[char], name: &[char]) -> bool {
    let n = e(name);
    re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--)|(?&)\s*{n}\b"
    ))
    .search(body, 0)
    .is_some()
}

enum Num {
    Value(i128),
    Invalid,
    Huge,
}

/// `int(text, 0)` as Python reads it (sign, `0x`/`0o`/`0b`, single underscores, no leading zeros in decimals).
fn int_base0(text: &[char]) -> Num {
    let t = strip(text);
    let (neg, t) = match t.first() {
        Some('-') => (true, &t[1..]),
        Some('+') => (false, &t[1..]),
        _ => (false, t),
    };
    let (base, digits): (u32, &[char]) = match (t.first(), t.get(1)) {
        (Some('0'), Some('x' | 'X')) => (16, &t[2..]),
        (Some('0'), Some('o' | 'O')) => (8, &t[2..]),
        (Some('0'), Some('b' | 'B')) => (2, &t[2..]),
        _ => (10, t),
    };
    let digits = if base != 10 && digits.first() == Some(&'_') { &digits[1..] } else { digits };
    if digits.is_empty() {
        return Num::Invalid;
    }
    let mut value: Option<i128> = Some(0);
    let mut previous = false;
    let mut nonzero = false;
    for (k, &c) in digits.iter().enumerate() {
        if c == '_' {
            if !previous || k + 1 == digits.len() {
                return Num::Invalid;
            }
            previous = false;
            continue;
        }
        let d = match c {
            'a'..='f' | 'A'..='F' if base == 16 => c.to_digit(16).unwrap(),
            _ => match super::pattern_repairs::digit_value(c) {
                Some(v) if v < base => v,
                _ => return Num::Invalid,
            },
        };
        if d != 0 {
            nonzero = true;
        }
        previous = true;
        value = value.and_then(|v| v.checked_mul(base as i128)).and_then(|v| v.checked_add(d as i128));
    }
    if base == 10 && digits[0] == '0' && nonzero {
        return Num::Invalid;
    }
    match value {
        Some(v) => Num::Value(if neg { -v } else { v }),
        None => Num::Huge,
    }
}

/// `_number(text)`: `Ok(None)` for anything that is not an integer literal; `Err(())` beyond 128 bits.
fn number(text: &[char]) -> Result<Option<i128>, ()> {
    let pointer = re(POINTER_LITERAL);
    let t = strip(text);
    let literal: Text = match pointer.match_at(t, 0).filter(|m| m[1] == Some(t.len())) {
        Some(m) => group(t, &m, 1).to_vec(),
        None => text.to_vec(),
    };
    match int_base0(&literal) {
        Num::Value(v) => Ok(Some(v)),
        Num::Invalid => Ok(None),
        Num::Huge => Err(()),
    }
}

/// `_block(clean, at)`.
fn block(clean: &[char], at: usize) -> (Option<usize>, Option<usize>) {
    let mut depth = 0i64;
    let mut i = at as isize;
    while i >= 0 {
        let c = clean[i as usize];
        if c == '}' {
            depth += 1;
        } else if c == '{' {
            if depth == 0 {
                let end = close(clean, i as usize, '{', '}');
                return (Some(i as usize), end.map(|x| x - 1));
            }
            depth -= 1;
        }
        i -= 1;
    }
    (None, None)
}

/// `_arm_siblings(clean, first, second)`.
fn arm_siblings(clean: &[char], first: usize, second: usize) -> bool {
    let (a_open, a_close) = block(clean, first);
    let (b_open, _) = block(clean, second);
    let (Some(a_open), Some(a_close), Some(b_open)) = (a_open, a_close, b_open) else { return false };
    if a_open == b_open {
        return false;
    }
    let rest = &clean[a_close + 1..];
    re(r"\s*else\s*\{").match_at(rest, 0).is_some() && rest.iter().position(|&c| c == '{').map(|p| p + a_close + 1) == Some(b_open)
}

/// `_groups(part, callee)`.
fn groups(part: &View, callee: &[char]) -> Vec<Vec<(usize, usize)>> {
    let mut out: Vec<Vec<(usize, usize)>> = vec![];
    for (start, end) in calls(part, callee) {
        let sib = out.last().map_or(false, |g| arm_siblings(&part.clean, g.last().unwrap().0, start));
        if sib {
            out.last_mut().unwrap().push((start, end));
        } else {
            out.push(vec![(start, end)]);
        }
    }
    out
}

fn join_args(parts: &[Text]) -> Text {
    parts.join(&[',', ' '][..])
}

fn arg_spans(part: &View, start: usize, end: usize) -> Vec<(usize, usize)> {
    let inner = &part.clean[start..end];
    if strip(inner).is_empty() {
        vec![]
    } else {
        split_args(inner)
    }
}

fn count_of(regs: &arity::Written) -> Option<usize> {
    let mut m = 0;
    for (r, _) in regs {
        m = m.max(argreg_index(r)? + 1);
    }
    Some(m)
}

/// `_stray_drops(...)`: `(edits, callee)` for each callee with one call in the C and one `jal`.
fn stray_drops(
    part: &View,
    header: &[char],
    callees: &[char],
    per_callee: &[(Text, Vec<arity::Written>)],
    skip: &[char],
    constants: &BTreeSet<i128>,
) -> Option<Vec<Vec<Edit>>> {
    let mut found = vec![];
    for (callee, sites) in per_callee {
        if callee == skip || sites.len() != 1 {
            continue;
        }
        let hits = calls(part, callee);
        if hits.len() != 1 {
            continue;
        }
        let (start, end) = hits[0];
        let spans = arg_spans(part, start, end);
        let count = count_of(&sites[0])?;
        if spans.len() <= count {
            continue;
        }
        let given: Vec<Text> = spans.iter().map(|&(x, y)| strip(&part.source[start + x..start + y]).to_vec()).collect();
        let mut stray = vec![];
        for g in &given[count..] {
            stray.push(number(g).ok()?);
        }
        if stray.iter().any(|s| s.is_none()) || !stray.iter().all(|s| constants.contains(&s.unwrap())) {
            continue;
        }
        if let Some(m) = definition(callees, callee) {
            if m.len() != count {
                continue;
            }
        }
        if header_counts(header, callee).iter().any(|&c| c != count as i64) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![(start, end, join_args(&given[..count]))];
        let decl = re_m(&format!(r"^[^\n;{{}}#]*\b{}\s*\(([^()]*)\)\s*;", e(callee))).search(slice(&part.clean, 0, part.opening), 0);
        if let Some(d) = decl {
            let g1 = group(&part.clean, &d, 1);
            if !strip(g1).is_empty() {
                let ps = params(g1);
                if has(g1, "...") || ps.len() != spans.len() {
                    continue;
                }
                let rep = if count == 0 { cs("void") } else { join_args(&ps[..count.min(ps.len())]) };
                edits.push((d[2].unwrap(), d[3].unwrap(), if rep.is_empty() { cs("void") } else { rep }));
            }
        }
        found.push(edits);
    }
    Some(found)
}

/// `variants(source, name, asm, header='', callees='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char], callees: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let before = rstrip(slice(&part.clean, 0, part.opening)).to_vec();
    let head_re = re(&format!(r"\b{}\s*\((?P<params>[^()]*)\)\s*$", e(name)));
    let Some(head) = head_re.search(&before, 0) else { return Some(vec![]) };
    let k = head_re.names["params"];
    let (hp0, hp1) = (head[2 * k].unwrap(), head[2 * k + 1].unwrap());
    let head_text = slice(&before, hp0, hp1).to_vec();
    if has(&head_text, "...") {
        return Some(vec![]);
    }
    let ps = params(&head_text);
    let names: Vec<Option<Text>> = ps.iter().map(|p| param_name(p)).collect();
    if names.iter().any(|n| n.is_none()) {
        return Some(vec![]);
    }
    let names: Vec<Text> = names.into_iter().flatten().collect();
    let sequence = arity::calls(asm, false, false)?;
    let mut per_callee: Vec<(Text, Vec<arity::Written>)> = vec![];
    for (callee, regs) in sequence {
        match per_callee.iter_mut().find(|(k, _)| *k == callee) {
            Some(entry) => entry.1.push(regs),
            None => per_callee.push((callee, vec![regs])),
        }
    }
    let mut result: Vec<(String, Text)> = vec![];
    for (callee, sites) in &per_callee {
        if callee.as_slice() == name {
            continue;
        }
        let found = groups(&part, callee);
        if found.len() != sites.len() {
            continue;
        }
        for (index, written) in sites.iter().enumerate() {
            let mut stage = 0;
            loop {
                let regs: arity::Written = if stage == 0 {
                    written.clone()
                } else {
                    let mut path: arity::Written = vec![];
                    for (reg, value) in written {
                        let slot = argreg_index(reg)?;
                        if !entry_arguments_reach_site(asm, callee, &[slot], &[], Some(index)).ok()? {
                            path.push((reg.clone(), value.clone()));
                        }
                    }
                    if path.len() == written.len() {
                        break;
                    }
                    path
                };
                stage += 1;
                if result.len() >= LIMIT {
                    return Some(result);
                }
                'body: {
                    let count = count_of(&regs)?;
                    let mut present = vec![];
                    for (r, _) in &regs {
                        present.push(argreg_index(r)?);
                    }
                    let untouched: Vec<usize> = (0..count).filter(|k| !present.contains(k)).collect();
                    if untouched.is_empty() {
                        break 'body;
                    }
                    let spans: Vec<Vec<(usize, usize)>> = found[index].iter().map(|&(s, en)| arg_spans(&part, s, en)).collect();
                    if spans.iter().any(|each| each.len() != count - untouched.len()) {
                        break 'body;
                    }
                    if !entry_arguments_reach_site(asm, callee, &untouched, &[], Some(index)).ok()? {
                        break 'body;
                    }
                    let slots: Vec<Text> = untouched.iter().map(|&k| if k < names.len() { names[k].clone() } else { cs(&format!("arg{k}")) }).collect();
                    let given: Vec<Vec<Text>> = found[index]
                        .iter()
                        .zip(&spans)
                        .map(|(&(start, _), each)| each.iter().map(|&(x, y)| strip(&part.source[start + x..start + y]).to_vec()).collect())
                        .collect();
                    let body = slice(&part.clean, part.opening, part.end);
                    if slots.iter().any(|slot| given.iter().any(|text| text.contains(slot) || assigned(body, slot))) {
                        break 'body;
                    }
                    if let Some(m) = definition(callees, callee) {
                        if m.len() != count {
                            break 'body;
                        }
                    }
                    if header_counts(header, callee).iter().any(|&c| c != count as i64) {
                        break 'body;
                    }
                    let top = untouched.iter().max().unwrap() + 1;
                    let added: Vec<Text> = (names.len()..top.max(names.len())).map(|k| cs(&format!("s32 arg{k}"))).collect();
                    let own = header_counts(header, name);
                    if !added.is_empty() && !own.is_empty() && own != BTreeSet::from([(ps.len() + added.len()) as i64]) {
                        break 'body;
                    }
                    let decl = re_m(&format!(r"^[^\n;{{}}#]*\b{}\s*\(([^()]*)\)\s*;", e(callee))).search(&before[..head[0].unwrap()], 0);
                    if let Some(d) = decl {
                        let g1 = group(&before, &d, 1);
                        if has(g1, "...") {
                            break 'body;
                        }
                        let s1 = strip(g1);
                        if !s1.is_empty() && s1 != cs("void").as_slice() && params(g1).len() != count {
                            break 'body;
                        }
                    }
                    let mut constants: BTreeSet<i128> = BTreeSet::new();
                    for each in &given {
                        for text in each {
                            if let Some(v) = number(text).ok()? {
                                constants.insert(v);
                            }
                        }
                    }
                    let drops = if constants.is_empty() { vec![] } else { stray_drops(&part, header, callees, &per_callee, callee, &constants)? };
                    let pointer = re(POINTER_LITERAL);
                    let casts: Vec<Vec<Option<Text>>> = given
                        .iter()
                        .map(|each| {
                            each.iter()
                                .map(|t| pointer.match_at(t, 0).filter(|m| m[1] == Some(t.len())).map(|m| group(t, &m, 1).to_vec()))
                                .collect()
                        })
                        .collect();
                    let mut prefixes = vec![false];
                    if casts.iter().any(|row| row.iter().any(|c| c.is_some())) {
                        prefixes.insert(0, true);
                    }
                    for uncast in prefixes {
                        let mut edits: Vec<Edit> = vec![];
                        for ((&(start, end), each), row) in found[index].iter().zip(&given).zip(&casts) {
                            let arguments: Vec<Text> =
                                row.iter().zip(each).map(|(m, text)| if uncast && m.is_some() { m.clone().unwrap() } else { text.clone() }).collect();
                            let mut filler = arguments.into_iter();
                            let mut parts: Vec<Text> = vec![];
                            for k in 0..count {
                                match untouched.iter().position(|&u| u == k) {
                                    Some(p) => parts.push(slots[p].clone()),
                                    None => parts.push(filler.next()?),
                                }
                            }
                            edits.push((start, end, join_args(&parts)));
                        }
                        if !added.is_empty() {
                            let mut all = ps.clone();
                            all.extend(added.iter().cloned());
                            edits.push((hp0, hp1, join_args(&all)));
                        }
                        let text = edit(&part.source, &edits);
                        if text != source && !result.iter().any(|(_, t)| *t == text) {
                            result.push((FAMILY.to_string(), text));
                        }
                        for more in &drops {
                            let mut both_edits = edits.clone();
                            both_edits.extend(more.iter().cloned());
                            let both = edit(&part.source, &both_edits);
                            if both != source && !result.iter().any(|(_, t)| *t == both) {
                                result.push((FAMILY.to_string(), both));
                            }
                        }
                    }
                }
                if stage == 2 {
                    break;
                }
            }
        }
    }
    let _ = blank;
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "untouched_slot_passthrough.variants" => {
            let header = a.get(3).map_or(vec![], |c| text(c));
            let callees = a.get(4).map_or(vec![], |c| text(c));
            match variants(&text(a[0]), &text(a[1]), &text(a[2]), &header, &callees) {
                Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
                None => Some("ni".to_string()),
            }
        }
        _ => None,
    }
}
