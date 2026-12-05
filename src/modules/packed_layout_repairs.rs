//! packed_layout_repairs.py: paired decode lifetimes and a proven wide object clear.
//! Public Python-named functions: `paired_decoders(source, name, header)` and `aligned_clear(source, name, header, objects)`.
//! `aligned_clear` answers `None` (ni) when an object name is not a plain ASCII identifier (the Python interpolates it
//! into a regular expression unescaped).
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, IDENT, INTEGER};
use super::operand_lifetime_repairs::{escaped, in_scope, local, typed_locals, visible};
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice, slice_from, span};
use std::collections::HashSet;

type Text = Vec<char>;

const DECODERS: &str = "paired_decoder_byte_reuse";
const WIDE_CLEAR: &str = "aligned_wide_zero_clear";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `paired_decoders(source, name, header)`; `None` where Python raises (an unclosed scope).
pub fn paired_decoders(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some((part, _)) = visible(source, name, header) else { return Some(vec![]) };
    let context = visible(source, name, header).unwrap().1;
    let clean = &part.clean;
    if re(r"\bgoto\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let types = typed_locals(&part, INTEGER);
    let tests = re(&format!(r"\bif\s*\(\s*({IDENT})\s*&\s*(?:0[xX]80|128)[uU]?\s*\)\s*\{{"));
    let assign = re(&format!(r"\s*({IDENT})\s*=(?!=)\s*([^;{{}}]+);"));
    let else_open = re(r"\s*else\s*\{");
    let mut captures: Vec<(Text, Text, Vec<(usize, usize, Text)>)> = vec![];
    for branch in finditer(&tests, clean, part.opening + 1, part.end - 1) {
        let b_end = span(&branch, 0).1;
        let Some(left_end) = close(clean, b_end - 1, '{', '}') else { continue };
        let alt = else_open.match_at(slice_from(clean, left_end), 0);
        let Some(alt) = alt else { continue };
        let right_start = left_end + alt[1].unwrap();
        let Some(right_end) = close(clean, right_start - 1, '{', '}') else { continue };
        let arms = [slice(clean, b_end, left_end - 1), slice(clean, right_start, right_end - 1)];
        let (Some(a0), Some(a1)) = (assign.match_at(arms[0], 0), assign.match_at(arms[1], 0)) else { continue };
        let assigns = [a0, a1];
        let destination = group(arms[0], &assigns[0], 1).to_vec();
        if destination != group(arms[1], &assigns[1], 1) {
            continue;
        }
        let high = group(clean, &branch, 1).to_vec();
        let (h, d) = (st(&high), st(&destination));
        let rhs0 = group(arms[0], &assigns[0], 2);
        let rhs1 = group(arms[1], &assigns[1], 2);
        let shift = re(&format!(r"\b{h}\s*&\s*(?:0[xX]7[fF]|127)[uU]?\s*\)\s*<<\s*8\b")).search(rhs0, 0);
        let source_byte = re(&format!(r"\b({IDENT})\s*\|")).search(rhs0, 0);
        if shift.is_none() || source_byte.is_none() || re(&format!(r"\b{h}\b")).search(rhs1, 0).is_none() {
            continue;
        }
        let low = group(rhs0, &source_byte.unwrap(), 1).to_vec();
        let l = st(&low);
        let distinct: HashSet<&Text> = [&destination, &high, &low].into_iter().collect();
        if distinct.len() != 3 {
            continue;
        }
        let mut ok = true;
        for v in [&low, &destination] {
            match local(&types, v) {
                Some((_, at)) if !escaped(part.body(), v) && in_scope(&part, *at, span(&branch, 0).0) => {}
                _ => ok = false,
            }
        }
        if !ok {
            continue;
        }
        let (low_type, low_at) = local(&types, &low).unwrap();
        let (dest_type, dest_at) = local(&types, &destination).unwrap();
        let _ = low_at;
        if low_type != dest_type || !["s32", "int", "signed int", "u32", "unsigned int"].contains(&st(low_type).as_str()) {
            continue;
        }
        if re(&format!(r"#\s*define\s+[^\n]*\b(?:{l}|{d})\b|volatile\s+[^;{{}}\n]*\b(?:{l}|{d})\b")).search(&context, 0).is_some() {
            continue;
        }
        if (0..2).any(|k| re(&format!(r"\b{l}\b")).search(slice_from(arms[k], assigns[k][1].unwrap()), 0).is_some()) {
            continue;
        }
        if re(&format!(r"\b{d}\s*=(?!=)")).find_all(part.body()).len() != 2 {
            continue;
        }
        let block = block_path(&part, span(&branch, 0).0);
        let scope_end = close(clean, *block.last()?, '{', '}')?;
        let post = slice(clean, right_end, scope_end - 1);
        let later = re(&format!(r"\b{l}\s*=(?!=)\s*[^;{{}}]+\[\s*1\s*\]\s*;")).search(post, 0);
        let limit = match &later {
            Some(m) => right_end + m[0].unwrap(),
            None => scope_end - 1,
        };
        let before = slice(clean, *dest_at, span(&branch, 0).0);
        let semi = before.iter().position(|&c| c == ';').map_or(0, |p| p + 1);
        let d_word = re(&format!(r"\b{d}\b"));
        if d_word.search(slice_from(before, semi), 0).is_some() || d_word.search(slice(clean, limit, part.end - 1), 0).is_some() {
            continue;
        }
        let middle = slice(clean, right_end, limit);
        if re(&format!(r"\b{l}\b")).search(middle, 0).is_some() || d_word.search(middle, 0).is_none() {
            continue;
        }
        let head = slice(clean, 0, span(&branch, 0).0);
        let init = re(&format!(r"\b{l}\s*=\s*[^;{{}}]+\[\s*1\s*\]\s*;\s*$")).search(head, 0);
        if init.is_none() {
            let earlier = finditer(&re(&format!(r"\b{l}\s*=(?!=)\s*([^;{{}}]+);")), head, 0, head.len());
            let Some(last) = earlier.last() else { continue };
            if re(r"\[\s*1\s*\]\s*$").search(group(head, last, 1), 0).is_none() {
                continue;
            }
        }
        let mut sites: Vec<(usize, usize, Text)> = vec![];
        for (k, origin) in [b_end, right_start].into_iter().enumerate() {
            let (a, b) = span(&assigns[k], 1);
            sites.push((origin + a, origin + b, low.clone()));
        }
        for m in re(&format!(r"(?<![.>\w]){d}\b")).find_all(middle) {
            sites.push((right_end + m[0].unwrap(), right_end + m[1].unwrap(), low.clone()));
        }
        captures.push((low, destination, sites));
        if captures.len() > 2 {
            return Some(vec![]);
        }
    }
    if captures.len() != 2 || captures[0].1 == captures[1].1 {
        return Some(vec![]);
    }
    let edits: Vec<(usize, usize, Text)> = captures.iter().flat_map(|c| c.2.iter().cloned()).collect();
    let distinct: HashSet<(usize, usize)> = edits.iter().map(|e| (e.0, e.1)).collect();
    if distinct.len() != edits.len() {
        return Some(vec![]);
    }
    Some(vec![(DECODERS.to_string(), edit(source, &edits))])
}

/// `aligned_clear(source, name, header, objects)`; `None` for an object that is not a plain ASCII identifier.
pub fn aligned_clear(source: &[char], name: &[char], header: &[char], objects: &[Text]) -> Option<Vec<(String, Text)>> {
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    let clean = &part.clean;
    let mut sorted: Vec<&Text> = objects.iter().collect();
    sorted.sort();
    let mut out: Vec<(String, Text)> = vec![];
    for symbol in sorted {
        let sym = st(symbol);
        if sym.is_empty() || !sym.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || sym.chars().next().unwrap().is_ascii_digit() {
            return None;
        }
        let upto = context.len() - clean.len() + part.opening;
        let wide = re(&format!(r"(?:^|[;}}])\s*(?:extern\s+)?(?:u64|s64|unsigned\s+long\s+long|long\s+long)\s+{sym}\s*;")).search(slice(&context, 0, upto), 0);
        if wide.is_none() || re(&format!(r"\bvolatile\b[^;{{}}]*\b{sym}\b|#\s*define\s+{sym}\b")).search(&context, 0).is_some() {
            continue;
        }
        let word = format!(r"\(\(\s*(?:u32|s32|unsigned\s+int|int)\s*\*\s*\)\s*&\s*{sym}\s*\)");
        let pattern = re(&format!(r"{word}\s*\[\s*([01])\s*\]\s*=\s*0[uU]?\s*;\s*{word}\s*\[\s*([01])\s*\]\s*=\s*0[uU]?\s*;"));
        for hit in finditer(&pattern, clean, part.opening + 1, part.end - 1) {
            let (hs, he) = span(&hit, 0);
            if group(clean, &hit, 1) == group(clean, &hit, 2) {
                continue;
            }
            if !matches!(rstrip(slice(clean, part.opening + 1, hs)).last(), None | Some(';') | Some('{') | Some('}')) {
                continue;
            }
            out.push((WIDE_CLEAR.to_string(), edit(source, &[(hs, he, format!("{sym} = 0;").chars().collect())])));
            if out.len() == 2 {
                return Some(out);
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let none = |x: &&str| *x == "none";
    let wrap = |v: Option<Vec<(String, Text)>>| v.map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])));
    match name {
        "packed_layout_repairs.paired_decoders" => {
            if a.len() != 3 || a.iter().any(none) { return Some("ni".into()); }
            Some(wrap(paired_decoders(&text(a[0]), &text(a[1]), &text(a[2]))))
        }
        "packed_layout_repairs.aligned_clear" => {
            if a.len() != 4 || a.iter().any(none) { return Some("ni".into()); }
            let objects: Vec<Text> = items(a[3]).iter().map(|x| text(x)).collect();
            Some(wrap(aligned_clear(&text(a[0]), &text(a[1]), &text(a[2]), &objects)))
        }
        _ => None,
    }
}
