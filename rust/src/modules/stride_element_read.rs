//! stride_element_read.py: a read wider than the stride its index is scaled by, written as an element of a table of that
//! stride. `variants(source, name)` agrees with the Python for every argument (no `None`).
use super::csource::grp;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, re, re_m, rstrip, Edit};
use super::wave5_l_util::{answer, Text};
use super::cs;

const FAMILY: &str = "stride_element_read";

fn width(t: &[char]) -> usize {
    match t.iter().collect::<String>().as_str() {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        _ => 4,
    }
}

type Read = (usize, usize, Text, Text, usize);

/// `_reads(part)`: `(start, end, table, index, stride)` for each read in the function wider than its stride.
fn reads(part: &View) -> Vec<Read> {
    let pattern = re(&format!(
        r"\*\s*\(\s*(s32|u32|int|s16|u16|short)\s*\*\s*\)\s*\(\s*(?:\(\s*({IDENT})\s*\*\s*([12])\s*\)\s*\+\s*({IDENT})|({IDENT})\s*\+\s*\(\s*({IDENT})\s*\*\s*([12])\s*\))\s*\)"
    ));
    let clean = &part.clean;
    let mut found = vec![];
    for hit in finditer(&pattern, clean, part.opening, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let a = hit[8].is_some();
        let (table, index, stride_t) = if a { (4, 2, 3) } else { (5, 6, 7) };
        let stride: usize = if grp(clean, &hit, stride_t).unwrap() == ['1'] { 1 } else { 2 };
        let ty = grp(clean, &hit, 1).unwrap();
        let before = rstrip(&clean[..hs]);
        let amp = before.last() == Some(&'&') && re(r"[\w)\]&]\s*&$").search(before, 0).is_none();
        if width(ty) <= stride || amp {
            continue;
        }
        if re(r"\s*(?:=(?!=)|[-+*/%&|^]=|<<=|>>=|\+\+|--)").match_at(clean, he).is_some() {
            continue;
        }
        found.push((hs, he, grp(clean, &hit, table).unwrap().to_vec(), grp(clean, &hit, index).unwrap().to_vec(), stride));
    }
    found
}

/// `_declaration(part, table)`: the span of the byte type of `extern <byte type> table[];`.
fn declaration(part: &View, table: &[char]) -> Option<(usize, usize)> {
    let t: String = table.iter().collect();
    let head = &part.clean[..part.opening];
    let m = re_m(&format!(
        r"^[ \t]*extern[ \t]+((?:unsigned[ \t]+|signed[ \t]+)?char|u8|s8)[ \t]+{t}[ \t]*\[[ \t]*\][ \t]*;"
    ))
    .search(head, 0)?;
    Some((m[2].unwrap(), m[3].unwrap()))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let found = reads(&part);
    if found.is_empty() {
        return vec![];
    }
    let mut out: Vec<(String, Text)> = vec![];
    for sign in 0..2 {
        let mut edits: Vec<Edit> = vec![];
        let mut typed: Vec<(Text, Edit)> = vec![];
        for (start, end, table, index, stride) in &found {
            let element = cs(if *stride == 1 { ["u8", "s8"][sign] } else { ["u16", "s16"][sign] });
            let declared = declaration(&part, table);
            let mine: Vec<&Read> = found.iter().filter(|r| &r.2 == table).collect();
            let t: String = table.iter().collect();
            let mut whole = false;
            if declared.is_some() {
                let mut strides: Vec<usize> = mine.iter().map(|r| r.4).collect();
                strides.sort();
                strides.dedup();
                whole = strides.len() == 1
                    && re(&format!(r"(?<![\w.>]){t}\b")).find_all(&part.clean).len() == mine.len() + 1;
            }
            let mut r: Text = vec![];
            if whole {
                let d = declared.unwrap();
                let e = (d.0, d.1, element.clone());
                match typed.iter_mut().find(|(k, _)| k == table) {
                    Some(slot) => slot.1 = e,
                    None => typed.push((table.clone(), e)),
                }
                r.extend_from_slice(table);
                r.push('[');
                r.extend_from_slice(index);
                r.push(']');
            } else {
                r.extend(cs("(("));
                r.extend_from_slice(&element);
                r.extend(cs(" *)"));
                r.extend_from_slice(table);
                r.extend(cs(")["));
                r.extend_from_slice(index);
                r.push(']');
            }
            edits.push((*start, *end, r));
        }
        edits.extend(typed.into_iter().map(|(_, e)| e));
        let text = edit(source, &edits);
        let item = (FAMILY.to_string(), text);
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stride_element_read.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
