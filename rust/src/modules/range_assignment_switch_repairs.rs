//! range_assignment_switch_repairs.py: m2c's compare tree with range tests over one variable, whose leaves assign constants,
//! written as a `switch`.
//!
//! `None` / `ni` (keep the Python): a constant of 2^100 or more (Python integers are unbounded), a nesting deeper than 300 ifs
//! (Python's recursion limit), `str.strip`-less `int(..., 0)` spellings Python rejects outside its `except` (the constants pass),
//! and the unsigned-variable `KeyError` Python raises when a tested constant is below the type's lowest sample.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, span};
use super::wave6m_util::*;
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

const FAMILY: &str = "range_assignment_switch";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?\s*(?:0[xX][0-9a-fA-F]+|\d+)";
const LIMIT: i128 = 1 << 100;

/// Python's `_Bail`, `IndexError` and `ValueError` (caught per tree: `Skip`) or anything that keeps the Python (`Ni`).
enum Fail {
    Skip,
    Ni,
}
type R<T> = Result<T, Fail>;

#[derive(Clone)]
enum Node {
    Set(Text, i128),
    If((Text, &'static str, i128), Vec<Node>, Vec<Node>),
}

fn rx(cell: &'static OnceLock<Regex>, p: String) -> &'static Regex {
    cell.get_or_init(|| re(&p))
}

fn re_cast() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    rx(&R, r"\(\s*(?:s32|int|signed|signed int|long)\s*\)\s*".into())
}
fn re_bare() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    rx(&R, format!(r"\(\s*({IDENT})\s*\)"))
}
fn re_unsigned_cast() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    rx(&R, r"\d[uU]\b|\(\s*(?:u8|u16|u32|unsigned)".into())
}
fn re_cmp1() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    rx(&R, format!(r"(?:({IDENT})\s*(==|!=|<=|>=|<|>)\s*({NUMBER}))\Z"))
}
fn re_cmp2() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    rx(&R, format!(r"(?:({NUMBER})\s*(==|!=|<=|>=|<|>)\s*({IDENT}))\Z"))
}
fn re_bool() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    rx(&R, format!(r"(?:(!?)\s*({IDENT}))\Z"))
}
fn re_assign() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    rx(&R, format!(r"({IDENT})\s*=(?!=)\s*({NUMBER}|{IDENT})[uUlL]*\s*;"))
}
fn re_ident_full() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    rx(&R, format!(r"(?:{IDENT})\Z"))
}
fn re_if() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    rx(&R, r"if\s*\(".into())
}
fn re_else() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    rx(&R, r"else\b".into())
}

fn op_static(op: &[char]) -> &'static str {
    match op.iter().collect::<String>().as_str() {
        "==" => "==",
        "!=" => "!=",
        "<=" => "<=",
        ">=" => ">=",
        "<" => "<",
        _ => ">",
    }
}

fn flip(op: &'static str) -> &'static str {
    match op {
        "<" => ">",
        ">" => "<",
        "<=" => ">=",
        ">=" => "<=",
        o => o,
    }
}

fn spell(k: i128) -> String {
    if -10 < k && k < 10 {
        k.to_string()
    } else if k < 0 {
        format!("-0x{:X}", -k)
    } else {
        format!("0x{k:X}")
    }
}

/// `_number(text)`: `int(text.replace(' ', ''), 0)`.
fn number(text: &[char]) -> R<i128> {
    let t: Text = text.iter().copied().filter(|&c| c != ' ').collect();
    if t.iter().any(|c| !c.is_ascii()) {
        return Err(Fail::Ni);
    }
    let (neg, rest) = match t.first() {
        Some('-') => (true, &t[1..]),
        _ => (false, &t[..]),
    };
    let rest: String = rest.iter().collect();
    let hex = rest.len() >= 2 && (rest.starts_with("0x") || rest.starts_with("0X"));
    let digits = if hex { &rest[2..] } else { &rest[..] };
    if digits.is_empty() || !digits.chars().all(|c| if hex { c.is_ascii_hexdigit() } else { c.is_ascii_digit() }) {
        return Err(Fail::Skip);
    }
    if !hex && digits.len() > 1 && digits.starts_with('0') && digits.chars().any(|c| c != '0') {
        return Err(Fail::Skip); // `int('010', 0)` raises
    }
    let v = i128::from_str_radix(digits, if hex { 16 } else { 10 }).map_err(|_| Fail::Ni)?;
    if v >= LIMIT {
        return Err(Fail::Ni);
    }
    Ok(if neg { -v } else { v })
}

/// `_condition(text)`.
fn condition(text: &[char]) -> R<(Text, &'static str, i128)> {
    let mut text = strip(text).to_vec();
    loop {
        let cast = sub_with_groups(re_cast(), &text, false);
        let new = sub_with_groups(re_bare(), &cast, true);
        if new == text {
            break;
        }
        text = new;
    }
    while text.first() == Some(&'(') && close_paren(&text, 0) == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    if re_unsigned_cast().search(&text, 0).is_some() {
        return Err(Fail::Skip);
    }
    if let Some(m) = re_cmp1().match_at(&text, 0) {
        return Ok((group(&text, &m, 1).to_vec(), op_static(group(&text, &m, 2)), number(group(&text, &m, 3))?));
    }
    if let Some(m) = re_cmp2().match_at(&text, 0) {
        let op = flip(op_static(group(&text, &m, 2)));
        let k = number(group(&text, &m, 1))?;
        return Ok((group(&text, &m, 3).to_vec(), op, k));
    }
    if let Some(m) = re_bool().match_at(&text, 0) {
        let bang = !group(&text, &m, 1).is_empty();
        return Ok((group(&text, &m, 2).to_vec(), if bang { "==" } else { "!=" }, 0));
    }
    Err(Fail::Skip)
}

/// `pattern.sub(r'\1' or '', text)`.
fn sub_with_groups(r: &Regex, text: &[char], keep_group: bool) -> Text {
    let mut out = vec![];
    let mut at = 0;
    for m in finditer(r, text, 0, text.len()) {
        let (a, b) = span(&m, 0);
        out.extend_from_slice(&text[at..a]);
        if keep_group {
            out.extend_from_slice(group(text, &m, 1));
        }
        at = b;
    }
    out.extend_from_slice(&text[at..]);
    out
}

fn ws(c: char) -> bool {
    c == ' ' || c == '\t' || c == '\n'
}

type Consts = Vec<(Text, i128)>;
type Tests = Vec<(Text, &'static str, i128)>;

fn block(clean: &[char], start: usize, stop: usize, constants: &Consts, tests: &mut Tests, depth: usize) -> R<Vec<Node>> {
    let mut items = vec![];
    let mut at = start;
    loop {
        while at < stop && ws(clean[at]) {
            at += 1;
        }
        if at >= stop {
            return Ok(items);
        }
        if let Some(m) = re_assign().match_at(clean, at) {
            if m[1].unwrap() <= stop {
                let raw = group(clean, &m, 2);
                let value = if re_ident_full().match_at(raw, 0).is_some() {
                    match constants.iter().find(|(n, _)| n == raw) {
                        Some((_, v)) => *v,
                        None => return Err(Fail::Skip),
                    }
                } else {
                    number(raw)?
                };
                items.push(Node::Set(group(clean, &m, 1).to_vec(), value));
                at = m[1].unwrap();
                continue;
            }
        }
        let (node, next) = if_node(clean, at, stop, constants, tests, depth)?;
        items.push(node);
        at = next;
    }
}

fn if_node(clean: &[char], at: usize, stop: usize, constants: &Consts, tests: &mut Tests, depth: usize) -> R<(Node, usize)> {
    if depth > 300 {
        return Err(Fail::Ni);
    }
    let Some(head) = re_if().match_at(clean, at) else { return Err(Fail::Skip) };
    let cond_open = head[1].unwrap() - 1;
    let cond_close = close_paren(clean, cond_open).ok_or(Fail::Skip)?;
    if cond_close > stop {
        return Err(Fail::Skip);
    }
    let test = condition(&clean[cond_open + 1..cond_close - 1])?;
    tests.push(test.clone());
    let mut then_open = cond_close;
    while ws(*clean.get(then_open).ok_or(Fail::Skip)?) {
        then_open += 1;
    }
    if clean[then_open] != '{' {
        return Err(Fail::Skip);
    }
    let then_close = close(clean, then_open, '{', '}').ok_or(Fail::Skip)?;
    let then = block(clean, then_open + 1, then_close - 1, constants, tests, depth + 1)?;
    let mut after = then_close;
    while after < stop && ws(clean[after]) {
        after += 1;
    }
    let mut other = vec![];
    let mut end = then_close;
    if re_else().match_at(clean, after).is_some() {
        let mut rest = after + 4;
        while ws(*clean.get(rest).ok_or(Fail::Skip)?) {
            rest += 1;
        }
        if clean[rest] == '{' {
            let else_close = close(clean, rest, '{', '}').ok_or(Fail::Skip)?;
            other = block(clean, rest + 1, else_close - 1, constants, tests, depth + 1)?;
            end = else_close;
        } else {
            let (node, e) = if_node(clean, rest, stop, constants, tests, depth + 1)?;
            other = vec![node];
            end = e;
        }
    }
    Ok((Node::If(test, then, other), end))
}

type Env = Vec<(Text, i128)>;

fn run(items: &[Node], value: i128, env: &mut Env) {
    for item in items {
        match item {
            Node::Set(name, v) => match env.iter_mut().find(|(n, _)| n == name) {
                Some(e) => e.1 = *v,
                None => env.push((name.clone(), *v)),
            },
            Node::If((_, op, k), then, other) => {
                let hit = match *op {
                    "==" => value == *k,
                    "!=" => value != *k,
                    "<" => value < *k,
                    "<=" => value <= *k,
                    ">" => value > *k,
                    _ => value >= *k,
                };
                run(if hit { then } else { other }, value, env);
            }
        }
    }
}

fn same(a: &Env, b: &Env) -> bool {
    a.len() == b.len() && a.iter().all(|(n, v)| b.iter().any(|(m, w)| m == n && w == v))
}

/// `_constants(body)`.
fn constants_of(body: &[char]) -> R<Consts> {
    let pat = re(&format!(r"\b({IDENT})\s*=(?!=)\s*({NUMBER})[uUlL]*\s*;"));
    let mut found: Vec<(Text, Vec<i128>)> = vec![];
    for m in finditer(&pat, body, 0, body.len()) {
        let name = group(body, &m, 1).to_vec();
        let v = number(group(body, &m, 2)).map_err(|_| Fail::Ni)?;
        match found.iter_mut().find(|(n, _)| *n == name) {
            Some(e) => e.1.push(v),
            None => found.push((name, vec![v])),
        }
    }
    let mut result = vec![];
    for (name, values) in found {
        let n: String = name.iter().collect();
        if values.len() == 1 && re(&format!(r"\b{n}\s*=(?!=)")).find_all(body).len() == 1 {
            result.push((name, values[0]));
        }
    }
    Ok(result)
}

fn variants_inner(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|i| i + sp.0) else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Ok(vec![]) };
    let constants = constants_of(&clean[opening..end])?;
    let mut result: Vec<(String, Text)> = vec![];
    let mut covered = 0;
    let head_re = re_m(r"^([ \t]*)if\s*\(");
    for hit in finditer(&head_re, &clean, 0, end) {
        let hs = span(&hit, 0).0;
        if hs < opening || hs < covered {
            continue;
        }
        let at = hit[3].unwrap();
        let mut tests: Tests = vec![];
        let tried: R<(usize, Vec<(i128, Env)>, BTreeSet<i128>, Text)> = (|| {
            let (node, stop) = if_node(&clean, at, end, &constants, &mut tests, 0)?;
            let variable = tests[0].0.clone();
            if tests.iter().any(|t| t.0 != variable) {
                return Err(Fail::Skip);
            }
            let kinds: BTreeSet<i128> = tests.iter().map(|t| t.2).collect();
            let v: String = variable.iter().collect();
            let declared = re(&format!(r"\b((?:unsigned\s+)?\w+)\s+{v}\s*[;,=)\[]")).search(&clean[..end], 0);
            let low: i128 = match declared {
                Some(d) if re(r"\b(?:u8|u16|u32|unsigned)\b").search(group(&clean, &d, 1), 0).is_some() => 0,
                _ => -(1 << 31),
            };
            let mut samples: BTreeSet<i128> = kinds.clone();
            samples.insert(low);
            samples.insert((1 << 31) - 1);
            for k in &kinds {
                samples.insert(k - 1);
                samples.insert(k + 1);
            }
            let samples: Vec<i128> = samples.into_iter().filter(|s| *s >= low).collect();
            let mut outcomes = vec![];
            for s in samples {
                let mut env = vec![];
                run(std::slice::from_ref(&node), s, &mut env);
                outcomes.push((s, env));
            }
            Ok((stop, outcomes, kinds, variable))
        })();
        let (stop, outcomes, kinds, variable) = match tried {
            Ok(x) => x,
            Err(Fail::Skip) => continue,
            Err(Fail::Ni) => return Err(Fail::Ni),
        };
        let generic: Vec<&Env> = outcomes.iter().filter(|(s, _)| !kinds.contains(s)).map(|(_, e)| e).collect();
        if generic.is_empty() || generic.iter().any(|g| !same(g, generic[0])) {
            continue;
        }
        let default: Env = generic[0].clone();
        let mut cases: Vec<(i128, Env)> = vec![];
        for k in &kinds {
            let Some((_, env)) = outcomes.iter().find(|(s, _)| s == k) else { return Err(Fail::Ni) };
            if !same(env, &default) {
                cases.push((*k, env.clone()));
            }
        }
        if cases.len() < 2 {
            continue;
        }
        let mut order: Vec<Text> = vec![];
        for env in cases.iter().map(|c| &c.1).chain([&default]) {
            for (v, _) in env {
                if !order.contains(v) {
                    order.push(v.clone());
                }
            }
        }
        let line_end: isize = clean[stop.saturating_sub(1)..].iter().position(|&c| c == '\n').map_or(-1, |i| (i + stop.saturating_sub(1)) as isize);
        let tail_end = if line_end < 0 { clean.len().saturating_sub(1) } else { line_end as usize };
        if stop < tail_end && !strip(&clean[stop..tail_end]).is_empty() {
            continue;
        }
        let indent: String = group(&clean, &hit, 1).iter().collect();
        let body = |env: &Env| -> String {
            let mut out = String::new();
            for v in &order {
                if let Some((_, val)) = env.iter().find(|(n, _)| n == v) {
                    out.push_str(&format!("{indent}  {} = {};\n", v.iter().collect::<String>(), spell(*val)));
                }
            }
            out.push_str(&format!("{indent}  break;\n"));
            out
        };
        let mut groups: Vec<(Vec<i128>, Env)> = vec![];
        for (k, env) in &cases {
            match groups.iter_mut().find(|g| same(&g.1, env)) {
                Some(g) => g.0.push(*k),
                None => groups.push((vec![*k], env.clone())),
            }
        }
        let mut shared = String::new();
        for (keys, env) in &groups {
            for k in keys {
                shared.push_str(&format!("{indent}case {}:\n", spell(*k)));
            }
            shared.push_str(&body(env));
        }
        let mut split = String::new();
        for (k, env) in &cases {
            split.push_str(&format!("{indent}case {}:\n{}", spell(*k), body(env)));
        }
        let var: String = variable.iter().collect();
        for labels in [shared, split] {
            let text = format!("{indent}switch ({var})\n{indent}{{\n{labels}{indent}default:\n{}{indent}}}\n", body(&default));
            let mut candidate: Text = source[..hs].to_vec();
            candidate.extend(chars(&text));
            let rest_from = (line_end + 1) as usize;
            candidate.extend_from_slice(&source[rest_from.min(source.len())..]);
            if !result.iter().any(|(_, t)| *t == candidate) {
                result.push((FAMILY.to_string(), candidate));
            }
        }
        covered = stop;
    }
    result.truncate(4);
    Ok(result)
}

/// `variants(source, name)`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    variants_inner(source, name).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "range_assignment_switch_repairs.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&chars(f)), s(t)]))))
        }
        _ => None,
    }
}
