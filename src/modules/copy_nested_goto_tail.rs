//! copy_nested_goto_tail.py: a labelled byte-zero store copied out of a nested `if` arm, jumping to its existing continuation.
//! Public Python-named function: `variants(source, name, header='')`; `Err(Ni)` where Python raises (answered `ni`).
use super::csource::find;
use super::integer_repair_support::{view, IDENT};
use super::join_tail_arm_split_repairs::{blocks, Block, Ni};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::escape;
use crate::scan::py_isspace;

type Text = Vec<char>;

pub const FAMILY: &str = "copy_nested_goto_tail";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn blank_text(t: &[char]) -> bool {
    t.iter().all(|&c| py_isspace(c))
}

fn starts_if(t: &[char]) -> bool {
    re(r"if\b").match_at(t, 0).is_some()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Ni> {
    let (part, span) = (view(source, name), find(source, name));
    let (Some(part), Some(span)) = (part, span) else { return Ok(vec![]) };
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    if re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)[ \t]*$")
        .search(&macros, 0)
        .is_none()
    {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let Some(closing) = clean[part.opening..part.end.min(clean.len())].iter().rposition(|&c| c == '}').map(|i| i + part.opening) else {
        return Ok(vec![]);
    };
    let Some(blocks): Option<Vec<Block>> = blocks(clean, part.opening + 1, closing)? else { return Ok(vec![]) };
    if blocks.is_empty() {
        return Ok(vec![]);
    }
    let label_re = re_m(&format!(
        r"^\s*((?!case\b|default\b){IDENT})\s*:\s*(M2C_FIELD\(\s*{IDENT}\s*,\s*u8\s*\*\s*,\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*\)\s*=\s*0[Uu]?\s*;)"
    ));
    let mut out: Vec<(&'static str, Text)> = vec![];
    for hit in finditer(&label_re, clean, part.opening + 1, part.end) {
        let label = group(clean, &hit, 1).to_vec();
        let store_span = (hit[4].unwrap(), hit[5].unwrap());
        let label_start = hit[2].unwrap();
        let store = &source[store_span.0..store_span.1];
        let base_hit = re(&format!(r"M2C_FIELD\(\s*({IDENT})")).search(store, 0).ok_or(Ni)?;
        let base = group(store, &base_hit, 1).to_vec();
        let base_text = esc(&base);
        let signature = slice(clean, span.0, part.opening);
        if re(&format!(r"\b{IDENT}\s*\*+\s*{base_text}\b")).search(signature, 0).is_none() {
            continue;
        }
        if re(&format!(r"\b{IDENT}\s+\**\s*{base_text}\s*(?:[;=,\[])")).search(slice(clean, part.opening, part.end), 0).is_some() {
            continue;
        }
        if re_m(&format!(r"^\s*#\s*define\s+{base_text}\b")).search(&macros, 0).is_some() {
            continue;
        }
        if re(r"/[*/]|#").search(slice(source, hit[0].unwrap(), hit[1].unwrap()), 0).is_some() {
            continue;
        }
        let mut holders: Vec<&Block> = blocks.iter().filter(|b| b.0 <= label_start && label_start < b.1).collect();
        holders.sort_by_key(|b| b.1 - b.0);
        if holders.is_empty() || !blank_text(slice(clean, hit[1].unwrap(), holders[0].1)) {
            continue;
        }
        let label_text = esc(&label);
        let jumps = re(&format!(r"\bgoto\s+{label_text}\s*;")).find_all(slice(clean, span.0, part.end));
        for jump in jumps {
            let (at, jend) = (span.0 + jump[0].unwrap(), span.0 + jump[1].unwrap());
            let mut common: Option<(usize, usize)> = None;
            'find: for (_, _, items) in &holders {
                for &(start, stop) in items {
                    if start <= label_start && label_start < stop && start <= at && at < stop && starts_if(slice(clean, start, stop)) {
                        common = Some((start, stop));
                        break 'find;
                    }
                }
            }
            let Some((start, stop)) = common else { continue };
            let mut safe = true;
            for (lo, hi, items) in &holders {
                let (lo, hi) = (*lo, *hi);
                if !(start < lo && hi < stop) {
                    continue;
                }
                let mut parent: Option<(usize, usize)> = None;
                'parent: for (block_lo, block_hi, entries) in &holders {
                    for &(a, b) in entries {
                        if *block_lo + 1 <= lo && hi < *block_hi && a + 1 <= lo && hi < b {
                            parent = Some((a, b));
                            break 'parent;
                        }
                    }
                }
                let Some(parent) = parent else {
                    safe = false;
                    break;
                };
                if !starts_if(slice(clean, parent.0, parent.1)) {
                    safe = false;
                    break;
                }
                let containing = items.iter().find(|&&(a, b)| a <= label_start && label_start < b);
                if lo != holders[0].0 {
                    if let Some(&(_, cb)) = containing {
                        if !blank_text(slice(clean, cb, hi)) {
                            safe = false;
                            break;
                        }
                    }
                }
            }
            if !safe {
                continue;
            }
            let mut join: Text = "decomp_tail_join".chars().collect();
            let region = slice(clean, span.0, part.end);
            while re(&format!(r"\b{}\b", join.iter().collect::<String>())).search(region, 0).is_some() {
                join.push('_');
            }
            let mut text: Text = source[..at].to_vec();
            text.extend_from_slice(store);
            text.extend(" goto ".chars());
            text.extend_from_slice(&join);
            text.push(';');
            text.extend_from_slice(slice(source, jend, stop));
            text.push('\n');
            text.extend_from_slice(&join);
            text.extend(": ;".chars());
            text.extend_from_slice(&source[stop.min(source.len())..]);
            out.push((FAMILY, text));
            if out.len() >= 8 {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if !(2..=3).contains(&a.len()) || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    let header = a.get(2).map_or(vec![], |h| text(h));
    match name {
        "copy_nested_goto_tail.variants" => Some(match variants(&text(a[0]), &text(a[1]), &header) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&crate::modules::cs(f)), s(t)])),
            Err(_) => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
