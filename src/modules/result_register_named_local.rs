//! result_register_named_local.py: an accumulated result handed to the local m2c named after the result register.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from, span, Edit};
use super::cs;

const FAMILY: &str = "result_register_named_local";
const LIMIT: usize = 2;

/// `_block(clean, pos, lo, hi)` (the Python loop; the typed kernel answers the same): the `{` that encloses `pos`
/// (or `lo`) and the `}` that closes that block, as `(start, end)`.
fn block(clean: &[char], pos: usize, lo: usize, hi: usize) -> Option<(usize, usize)> {
    let (mut depth, mut i) = (0i64, pos);
    while i > lo {
        i -= 1;
        if clean[i] == '}' {
            depth += 1;
        } else if clean[i] == '{' {
            if depth == 0 {
                break;
            }
            depth -= 1;
        }
    }
    let start = i;
    depth = 0;
    for j in pos..hi.min(clean.len()) {
        if clean[j] == '{' {
            depth += 1;
        } else if clean[j] == '}' {
            if depth == 0 {
                return Some((start, j));
            }
            depth -= 1;
        }
    }
    None
}

/// `_read_later(text, x)`.
fn read_later(text: &[char], x: &str) -> bool {
    match re(&format!(r"\b{x}\b")).search(text, 0) {
        Some(found) => re(r"\s*=(?!=)").match_at(slice_from(text, found[1].unwrap()), 0).is_none(),
        None => false,
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let body = slice(clean, lo, hi);
    if re(r"\bvolatile\b").search(body, 0).is_some() {
        return vec![];
    }
    let mut out = vec![];
    let sum = re_m(r"^([ \t]*)([A-Za-z_]\w*)\s*=\s*(?:(.+?)\s*\+\s*\2|\2\s*\+\s*(.+?))\s*;[ \t]*$");
    for m in finditer(&sum, clean, lo, hi) {
        let (ms, me) = span(&m, 0);
        let (xs, xe) = span(&m, 2);
        let x: String = clean[xs..xe].iter().collect();
        let Some(blk) = block(clean, ms, lo, hi) else { continue };
        if re_m(&format!(r"^[ \t]*(?:s32|u32|int|long)\s+{x}\s*;")).search(body, 0).is_none() {
            continue;
        }
        let inside = slice(clean, blk.0, blk.1);
        let rest_of_block = slice(clean, me, blk.1);
        let reads = re(&format!(r"\b{x}\b")).find_all(rest_of_block);
        if reads.len() != 1 || read_later(slice(clean, blk.1, hi), &x) {
            continue;
        }
        for z in ["temp_v0", "var_v0", "temp_v1", "var_v1"] {
            let declared = re_m(&format!(r"^[ \t]*(?:s32|u32|int|long)\s+{z}\s*;[ \t]*\n")).search(body, 0);
            let Some(d) = declared else { continue };
            let zr = re(&format!(r"\b{z}\b"));
            let mut others = body[..d[0].unwrap()].to_vec();
            others.extend_from_slice(&body[d[1].unwrap()..]);
            if zr.search(inside, 0).is_some() || zr.search(&others, 0).is_none() {
                continue;
            }
            let at = me + reads[0][0].unwrap();
            let edits: Vec<Edit> = vec![(xs, xe, cs(z)), (at, at + x.chars().count(), cs(z))];
            out.push((cs(FAMILY), edit(source, &edits)));
            break;
        }
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "result_register_named_local.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
