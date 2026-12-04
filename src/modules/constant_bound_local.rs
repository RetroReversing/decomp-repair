//! constant_bound_local.py: a loop compared with a literal a local is set to just afterwards, written with the local
//! set before the loop.
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{close, finditer, group, py_int, re, rstrip, slice, span};
use super::{cs, escape};

const FAMILY: &str = "constant_bound_local";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[1-9]\d*)[uU]?";
const LIMIT: usize = 8;

/// `_value(text)`: `int(text.rstrip('uU'), 0)`. `None`: does not fit an `i128` or has a non-ASCII digit (keep the Python).
fn value(text: &[char]) -> Option<i128> {
    let mut t = text;
    while let Some(&c) = t.last() {
        if c == 'u' || c == 'U' {
            t = &t[..t.len() - 1];
        } else {
            break;
        }
    }
    if !t.iter().all(|c| c.is_ascii()) {
        return None;
    }
    let hex = t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X');
    py_int(t, if hex { 16 } else { 10 })
}

fn norm_type(t: &[char]) -> String {
    let s: String = t.iter().collect();
    s.split(|c: char| crate::scan::py_isspace(c)).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ")
}

/// `variants(source, name)`. `None`: a constant too large for an `i128` (keep the Python).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let kinds: Vec<(Vec<char>, String)> = locals_for(&part).iter().map(|d| (d.name(&part).to_vec(), norm_type(d.type_(&part)))).collect();
    let kind_of = |n: &[char]| kinds.iter().rev().find(|(k, _)| k == n).map(|(_, t)| t.clone());
    let assign_re = re(&format!(r"(?<=[;{{}}])(?P<gap>\s*)(?P<name>{IDENT})\s*=\s*(?P<value>{NUMBER})\s*;"));
    let (gname, gvalue) = (assign_re.names["name"], assign_re.names["value"]);
    let loop_re = re(r"(?<![\w])while\s*\(");
    let bound_re = re(&format!(r"(?:<=|>=|==|!=|(?<![<>-])[<>])\s*(?P<value>{NUMBER})\s*(?=\)|&&|\|\|)"));
    let bvalue = bound_re.names["value"];
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for lp in finditer(&loop_re, clean, part.opening, part.end) {
        let (ls, le) = (lp[0].unwrap(), lp[1].unwrap());
        let before = rstrip(&clean[..ls]);
        if !matches!(before.last(), Some(';') | Some('{') | Some('}')) {
            continue;
        }
        let paren = le - 1;
        let Some(after) = close(clean, paren, '(', ')') else { continue };
        if after == 0 {
            continue;
        }
        let mut rest = after;
        while rest < clean.len() && crate::scan::py_isspace(clean[rest]) {
            rest += 1;
        }
        let stop = if clean.get(rest) == Some(&'{') {
            close(clean, rest, '{', '}')
        } else {
            clean[rest.min(clean.len())..].iter().position(|&c| c == ';').map(|p| rest + p + 1)
        };
        let Some(stop) = stop else { continue };
        if stop == 0 {
            continue;
        }
        let inner = &clean[..after];
        for bound in finditer(&bound_re, inner, paren, after) {
            let v = value(group(inner, &bound, bvalue))?;
            for assign in finditer(&assign_re, clean, stop, part.end) {
                let local = group(clean, &assign, gname);
                let avalue = group(clean, &assign, gvalue);
                let allowed: &[&str] = if v > 0x7FFF_FFFF { &["u32", "unsigned int"] } else { &["s32", "int", "signed int"] };
                let kind_ok = kind_of(local).map_or(false, |k| allowed.contains(&k.as_str()));
                if value(avalue)? != v || !kind_ok {
                    continue;
                }
                let ns = span(&assign, gname).0;
                let between = slice(clean, ls, ns);
                let tail = slice(clean, stop, ns);
                let word = re(&format!(r"\b{}\b", escape(local).iter().collect::<String>()));
                if word.search(between, 0).is_some() || tail.contains(&'{') || tail.contains(&'}') {
                    continue;
                }
                let mut ins = local.to_vec();
                ins.extend(" = ".chars());
                ins.extend_from_slice(avalue);
                ins.extend(";\n    ".chars());
                let (vs, ve) = span(&bound, bvalue);
                let changes = vec![(ls, ls, ins), (vs, ve, local.to_vec()), (assign[0].unwrap(), assign[1].unwrap(), vec![])];
                let text = edit(source, &changes);
                let item = (cs(FAMILY), text);
                if !out.contains(&item) {
                    out.push(item);
                }
                if out.len() >= LIMIT {
                    return Some(out);
                }
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_bound_local.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}
