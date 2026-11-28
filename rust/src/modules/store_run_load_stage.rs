//! store_run_load_stage.py: a field loaded at the end of a run of stores, read into a local ahead of the run.
//! `variants` answers `None` (keep the Python) when a field offset is one Python's `int(text, 0)` rejects (a decimal with a
//! leading zero), holds a non-ASCII digit, or has more than 30 digits, or the function's braces do not pair.
use super::arm_block_support::{brace_pairs, statements};
use super::csource::rfind_char;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, span, Edit};
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;

const FAMILY: &str = "store_run_load_stage";
const LOCAL: &str = "temp_load";
type S = Vec<char>;

fn chars(s: &str) -> S {
    s.chars().collect()
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}

/// `_offset(text)`: `int(text, 0)`; `None` when Python raises or the number is out of this port's domain.
fn offset(t: &[char]) -> Option<i128> {
    if t.len() > 30 || t.iter().any(|c| !c.is_ascii()) {
        return None;
    }
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x") {
        return i128::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return None;
    }
    s.parse().ok()
}

fn gn(r: &Regex, t: &[char], m: &[Option<usize>], n: &str) -> S {
    group(t, m, r.names[n]).to_vec()
}

fn field_pattern() -> String {
    format!(
        r"M2C_FIELD\(\s*(?P<base>{IDENT})\s*,\s*(?P<const>const\s+)?(?P<type>[su](?:8|16|32)|f32)\s*\*\s*,\s*(?P<off>0x[0-9A-Fa-f]+|\d+)\s*\)"
    )
}

type Site = (Vec<Edit>, S);

/// `_sites(source, part)`: `None` when Python raises or the domain is left.
fn sites(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Vec<Site>> {
    let field = re(&field_pattern());
    let store_re = rx(&[&cs(&format!(r"\A(?P<lhs>{})\s*=(?!=)\s*(?P<value>[^;{{}}]+);\Z", field_pattern()))], DOTALL);
    let plain = re(&format!(r"\A(?:\([su](?:8|16|32)\)\s*)?-?(?:{IDENT}|0x[0-9A-Fa-f]+|\d+(?:\.\d+)?f?)\Z"));
    let fence_re = rx(&[&cs(r"\Ado\s*\{\s*(?P<body>[^{}]*;)\s*\}\s*while\s*\(\s*0\s*\)\s*;\Z")], DOTALL);
    let call = re(r"\b(?!M2C_FIELD\b)[A-Za-z_]\w*\s*\(|\+\+|--");
    let mut found = vec![];
    let mut pairs = brace_pairs(clean, opening as isize, end as isize)??;
    pairs.sort();
    for (block_open, block_close) in pairs {
        let units = statements(clean, block_open as isize + 1, block_close as isize)?;
        let stores: Vec<Option<Vec<Option<usize>>>> =
            units.iter().map(|&(a, b)| store_re.match_at(slice(clean, a, b), 0)).collect();
        let text_of = |i: usize| slice(clean, units[i].0, units[i].1);
        for index in 0..stores.len() {
            let Some(store) = &stores[index] else { continue };
            let st = text_of(index);
            let value = gn(&store_re, st, store, "value");
            if call.search(&value, 0).is_some() {
                continue;
            }
            let loads = finditer(&field, &value, 0, value.len());
            let count = value.windows(9).filter(|w| w.iter().collect::<String>() == "M2C_FIELD").count();
            if loads.len() != 1 || count != 1 {
                continue;
            }
            let load = &loads[0];
            let sbase = gn(&store_re, st, store, "base");
            if gn(&field, &value, load, "base") == sbase {
                continue;
            }
            let mut first = index;
            while first > 0 {
                let Some(earlier) = &stores[first - 1] else { break };
                let et = text_of(first - 1);
                if gn(&store_re, et, earlier, "base") != sbase {
                    break;
                }
                let ev = gn(&store_re, et, earlier, "value");
                if plain.match_at(strip(&ev), 0).is_none() {
                    break;
                }
                if offset(&gn(&store_re, et, earlier, "off"))? == offset(&gn(&field, &value, load, "off"))? {
                    break;
                }
                first -= 1;
            }
            if first == index {
                continue;
            }
            let start = units[first].0;
            let line = (rfind_char(source, '\n', start) + 1) as usize;
            let indent: S = source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').cloned().collect();
            let (v0, _) = span(store, store_re.names["value"]);
            let at = units[index].0 + v0 + load[0].unwrap();
            let len = load[1].unwrap() - load[0].unwrap();
            let text = source[at..at + len].to_vec();
            let mut ins = indent;
            ins.extend(chars(LOCAL));
            ins.extend(chars(" = "));
            ins.extend_from_slice(&text);
            ins.extend(chars(";\n"));
            let mut edits: Vec<Edit> = vec![(at, at + len, chars(LOCAL)), (line, line, ins)];
            if first > 0 {
                let (p, q) = units[first - 1];
                if let Some(f) = fence_re.match_at(slice(clean, p, q), 0) {
                    let (b0, b1) = span(&f, fence_re.names["body"]);
                    if clean[p + b0..p + b1].iter().filter(|&&c| c == ';').count() == 1 {
                        edits.push((p, q, source[p + b0..p + b1].to_vec()));
                    }
                }
            }
            found.push((edits, gn(&field, &value, load, "type")));
        }
    }
    Some(found)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(S, S)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(&format!(r"\b{LOCAL}\w*\b")).search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    let found = sites(source, &part.clean, part.opening, part.end)?;
    if found.is_empty() {
        return Some(vec![]);
    }
    let nl = part.clean[part.opening..].iter().position(|&c| c == '\n').map_or(0, |p| part.opening + p + 1);
    let mut indent: S = source[nl.min(source.len())..].iter().take_while(|&&c| c == ' ' || c == '\t').cloned().collect();
    if indent.is_empty() {
        indent = chars("    ");
    }
    let child = |chosen: &[&Site]| -> S {
        let mut types: Vec<S> = vec![];
        let mut edits: Vec<Edit> = vec![];
        for (site_edits, kind) in chosen.iter().map(|s| (&s.0, &s.1)) {
            if !types.contains(kind) {
                types.push(kind.clone());
            }
            let mut local = chars(LOCAL);
            if *kind != types[0] {
                local.push('_');
                local.extend_from_slice(kind);
            }
            for (a, b, new) in site_edits {
                let pat = chars(LOCAL);
                let at = new.windows(pat.len()).position(|w| w == pat.as_slice());
                let n = match at {
                    Some(p) => {
                        let mut t = new[..p].to_vec();
                        t.extend_from_slice(&local);
                        t.extend_from_slice(&new[p + pat.len()..]);
                        t
                    }
                    None => new.clone(),
                };
                edits.push((*a, *b, n));
            }
        }
        let mut declared: S = vec![];
        for kind in &types {
            declared.extend_from_slice(&indent);
            declared.extend_from_slice(kind);
            declared.push(' ');
            declared.extend(chars(LOCAL));
            if *kind != types[0] {
                declared.push('_');
                declared.extend_from_slice(kind);
            }
            declared.extend(chars(";\n"));
        }
        edits.push((nl, nl, declared));
        edit(source, &edits)
    };
    let mut out = vec![];
    if found.len() > 1 {
        let all: Vec<&Site> = found.iter().collect();
        out.push((chars(FAMILY), child(&all)));
    }
    for site in &found {
        out.push((chars(FAMILY), child(&[site])));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_run_load_stage.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}
