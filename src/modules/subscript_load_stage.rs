//! subscript_load_stage.py: an array load that indexes another array, written into a local first. Complete for every
//! argument (no keep-Python domain) except when a helper walker would raise in Python (then `None`, keep the Python).
use super::c_scan::{close, enclosing_block, header_before};
use super::guarded_loop_for::written_before_read;
use super::integer_repair_support::{decl_regex, edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "subscript_load_stage";
const LIMIT: usize = 12;
const PER_LOAD: usize = 4;
const NEW_LOCAL: &str = "__repair_index";

fn contains(t: &[char], needle: &[char]) -> bool {
    needle.is_empty() || t.windows(needle.len()).any(|w| w == needle)
}

fn count(t: &[char], c: char) -> usize {
    t.iter().filter(|&&x| x == c).count()
}

/// `_nested_loads(text)`: `(start, end)` of every `a[..]...[..]` that sits inside another subscript's brackets.
fn nested_loads(text: &[char]) -> Option<Vec<(usize, usize)>> {
    let mut found = vec![];
    let base_re = re(r"(?<![\w.>])[A-Za-z_]\w*\s*\[");
    let following_re = re(r"\s*\[");
    for base in base_re.find_all(text) {
        let before = &text[..base[0].unwrap()];
        if count(before, '[') <= count(before, ']') || rstrip(before).last() == Some(&'&') {
            continue;
        }
        let mut end = close(text, base[1].unwrap() as isize - 1, &['['], &[']'])?;
        while end >= 0 {
            let Some(f) = following_re.match_at(text, end as usize + 1) else { break };
            end = close(text, f[1].unwrap() as isize - 1, &['['], &[']'])?;
        }
        if end >= 0 {
            found.push((base[0].unwrap(), end as usize + 1));
        }
    }
    Some(found)
}

fn is_loop_header(h: &[char]) -> bool {
    re(r"^(?:for|while|do)\b").match_at(h, 0).is_some()
}

/// `_free(clean, name, start, stop, low, high)`.
fn free(clean: &[char], name: &[char], start: usize, stop: usize, low: usize, high: usize) -> Option<bool> {
    let n: String = escape(name).iter().collect();
    if re(&format!(r"\b{n}\b")).search(slice(clean, start, stop), 0).is_some()
        || re(&format!(r"(?&)\s*{n}\b")).search(slice(clean, low, high), 0).is_some()
    {
        return Some(false);
    }
    if !written_before_read(clean, stop, low, high, name) {
        return Some(false);
    }
    let mut block = enclosing_block(clean, start as isize, low as isize)?;
    while block >= 0 {
        if is_loop_header(&header_before(clean, block)?) {
            let last = close(clean, block, &['{'], &['}'])?;
            if last < 0 || !written_before_read(clean, block as usize + 1, block as usize + 1, last as usize, name) {
                return Some(false);
            }
        }
        block = enclosing_block(clean, block, low as isize)?;
    }
    Some(true)
}

fn ws_norm(t: &[char]) -> String {
    let mut out = String::new();
    let mut in_ws = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

/// `variants(source, name, header='')`: `None` to keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let new_local = cs(NEW_LOCAL);
    if contains(source, &new_local) {
        return Some(vec![]);
    }
    let (clean, low, high) = (&part.clean, part.opening + 1, part.end);
    let mut locals_: Vec<Text> = vec![];
    for m in finditer(&decl_regex(), clean, low, high) {
        let kind = ws_norm(group(clean, &m, 1));
        if ["s32", "int", "u32", "unsigned int"].contains(&kind.as_str()) && enclosing_block(clean, m[0].unwrap() as isize, low as isize)? < 0 {
            locals_.push(group(clean, &m, 2).to_vec());
        }
    }
    let statement = re_m(r"^[ \t]*([^\s;{}][^;{}=\n()]*=(?!=)[^;{}]*;)");
    let mut children: Vec<(String, Text)> = vec![];
    for st in finditer(&statement, clean, low, high) {
        let (start, stop) = span(&st, 1);
        if !matches!(rstrip(&clean[..start]).last(), Some(';') | Some('{') | Some('}')) {
            continue;
        }
        let text = &clean[start..stop];
        let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent = &source[line..start];
        let mut seen: Vec<Text> = vec![];
        let loads = nested_loads(text)?;
        for &(first, last) in &loads {
            let load = source[start + first..start + last].to_vec();
            if seen.contains(&load) {
                continue;
            }
            seen.push(load.clone());
            let spots: Vec<(usize, usize)> = loads.iter().copied().filter(|&(a, b)| source[start + a..start + b] == load[..]).collect();
            let mut frees: Vec<Text> = vec![];
            for l in &locals_ {
                if free(clean, l, start, stop, low, high)? {
                    frees.push(l.clone());
                }
            }
            let chosen: Vec<Text> = if frees.is_empty() { vec![new_local.clone()] } else { frees.into_iter().take(PER_LOAD).collect() };
            for local in chosen {
                let mut ins = local.clone();
                ins.extend(cs(" = "));
                ins.extend(&load);
                ins.extend(cs(";\n"));
                ins.extend(indent);
                let mut changes: Vec<Edit> = vec![(start, start, ins)];
                for &(a, b) in &spots {
                    changes.push((start + a, start + b, local.clone()));
                }
                if local == new_local {
                    changes.push((low, low, cs(&format!("\n  s32 {NEW_LOCAL};"))));
                }
                children.push((FAMILY.into(), edit(source, &changes)));
            }
        }
    }
    children.truncate(LIMIT);
    Some(children)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "subscript_load_stage.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
