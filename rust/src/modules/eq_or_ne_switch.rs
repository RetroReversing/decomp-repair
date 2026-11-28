//! eq_or_ne_switch.py: m2c's `(v == K1) || (v != K2)` test written as the switch with a shared `default`.
//! `variants` answers `None` (keep the Python) when a constant is a decimal with leading zeros (Python's `int(x, 0)`
//! raises) or does not fit 128 bits.
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

const FAMILY: &str = "eq_or_ne_switch";
const LIMIT: usize = 8;
const ID: &str = r"[A-Za-z_][\w.\[\]>-]*";
const NUM: &str = r"-?(?:0[xX][0-9A-Fa-f]+|\d+)";

fn if_rx() -> Regex {
    rx(&[&cs(&format!(
        r"^(?P<indent>[ \t]*)(?P<lead>\}} else )?if \((?:\((?P<v1>{ID}) == (?P<k1>{NUM})\) \|\| \((?P=v1) != (?P<k2>{NUM})\)|\((?P<v2>{ID}) != (?P<k4>{NUM})\) \|\| \((?P=v2) == (?P<k3>{NUM})\))\) \{{[ \t]*\n"
    ))], MULTILINE)
}

fn int0(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    let (neg, body) = match s.strip_prefix('-') { Some(r) => (true, r), None => (false, s.as_str()) };
    let v = if body.starts_with("0x") || body.starts_with("0X") {
        i128::from_str_radix(&body[2..], 16).ok()?
    } else {
        if body.len() > 1 && body.starts_with('0') && body.chars().any(|c| c != '0') { return None; }
        body.parse::<i128>().ok()?
    };
    Some(if neg { -v } else { v })
}

/// (index of the closing brace, index after its line), or (-1, -1).
fn block(source: &[char], start: usize) -> (isize, isize) {
    let mut depth = 1;
    for (k, &c) in source[start..].iter().enumerate() {
        if c == '{' { depth += 1; } else if c == '}' { depth -= 1; } else { continue; }
        if depth == 0 {
            let close = start + k;
            let end = source[close..].iter().position(|&c| c == '\n').map_or(source.len(), |p| close + p + 1);
            return (close as isize, end as isize);
        }
    }
    (-1, -1)
}

fn indent_body(body: &[char], extra: &str) -> String {
    let mut end = body.len();
    while end > 0 && body[end - 1] == '\n' { end -= 1; }
    let mut out = String::new();
    for line in body[..end].split(|c| *c == '\n') {
        if line.iter().any(|c| !py_isspace(*c)) {
            out.push_str(extra);
            out.extend(line);
        }
        out.push('\n');
    }
    out
}

fn line_start(source: &[char], before: usize) -> usize {
    source[..before].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

fn st(v: &[char]) -> String { v.iter().collect() }

fn rewrites(source: &[char], c: &[Option<usize>], rg: &Regex) -> Option<Vec<Vec<char>>> {
    let n = |name: &str| -> Option<Vec<char>> {
        let i = *rg.names.get(name)?;
        match (c[2 * i], c[2 * i + 1]) { (Some(a), Some(b)) => Some(source[a..b].to_vec()), _ => None }
    };
    let variable = n("v1").or_else(|| n("v2")).unwrap();
    let k_eq = n("k1").or_else(|| n("k3")).unwrap();
    let k_ne = n("k2").or_else(|| n("k4")).unwrap();
    if int0(&k_eq)? == int0(&k_ne)? { return Some(vec![]); }
    let (hs, he) = (c[0].unwrap(), c[1].unwrap());
    let (then_close, _) = block(source, he);
    if then_close < 0 { return Some(vec![]); }
    let then_close = then_close as usize;
    let rest = &source[then_close..];
    let found = rx(&[&cs(r"\}[ \t]*else[ \t]*\{[ \t]*\n")], 0).match_at(rest, 0);
    let found_end = match found { Some(f) => f[1].unwrap(), None => return Some(vec![]) };
    let else_start = then_close + found_end;
    let (else_close, end) = block(source, else_start);
    if else_close < 0 { return Some(vec![]); }
    let (else_close, end) = (else_close as usize, end as usize);
    let tb_end = line_start(source, then_close);
    let then_body: &[char] = if he <= tb_end { &source[he..tb_end] } else { &[] };
    let eb_end = line_start(source, else_close);
    let else_body: &[char] = if else_start <= eb_end { &source[else_start..eb_end] } else { &[] };
    let both: Vec<char> = then_body.iter().chain(else_body.iter()).copied().collect();
    if rx(&[&cs(r"\bbreak\b")], 0).search(&both, 0).is_some() { return Some(vec![]); }
    let indent = st(&n("indent").unwrap());
    let nested = n("lead").is_some();
    let pad = format!("{indent}{}", if nested { "    " } else { "" });
    let extra = if nested { "    " } else { "" };
    let case_a = format!("{}{pad}    break;\n", indent_body(then_body, extra));
    let case_b = format!("{}{pad}    break;\n", indent_body(else_body, extra));
    let (k_eq, k_ne, variable) = (st(&k_eq), st(&k_ne), st(&variable));
    let mut out = vec![];
    for default_first in [true, false] {
        let cases = if default_first {
            format!("{pad}default:\n{pad}case {k_eq}:\n{case_a}{pad}case {k_ne}:\n{case_b}")
        } else {
            format!("{pad}case {k_ne}:\n{case_b}{pad}default:\n{pad}case {k_eq}:\n{case_a}")
        };
        let switch = format!("{pad}switch ({variable}) {{\n{cases}{pad}}}\n");
        let text = if nested { format!("{indent}}} else {{\n{switch}{indent}}}\n") } else { switch };
        let mut r: Vec<char> = source[..hs].to_vec();
        r.extend(text.chars());
        r.extend_from_slice(&source[end..]);
        out.push(r);
    }
    Some(out)
}

pub fn variants(source: &[char], _name: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let rg = if_rx();
    let mut result = vec![];
    for c in rg.find_all(source) {
        for t in rewrites(source, &c, &rg)? {
            result.push((FAMILY.to_string(), t));
        }
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "eq_or_ne_switch.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
