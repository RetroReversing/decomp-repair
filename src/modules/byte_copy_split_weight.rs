//! byte_copy_split_weight.py: a byte value GCC 2.7.2's cse folds away, kept in a register of its own and given the loop
//! weight to win a saved one (`variants`). Complete.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, re, slice};
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;

const FAMILY: &str = "byte_copy_split_weight";
const REREAD: &str = "byte_sum_reread_copy";
const WEIGHT: &str = "store_pointer_weight";
const SHIFT: &str = "shifted_index_base";
const LIMIT: usize = 12;
const COPY: &str = "_bc";
const POINTER: &str = "pp_bw";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

type Store = (usize, usize, (usize, usize), Text);

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn contains(hay: &[char], needle: &str) -> bool {
    let n = cs(needle);
    n.is_empty() || hay.windows(n.len()).any(|w| w == &n[..])
}

fn find_nl(clean: &[char], from: usize) -> Option<usize> {
    (from..clean.len()).find(|&i| clean[i] == '\n')
}

fn declared_end(clean: &[char], part: &View) -> Option<usize> {
    let declaration = re(r"[ \t]*(?:(?:register|volatile|const|unsigned|signed|struct|union)\s+)*[A-Za-z_]\w*[\s*]+\**\s*[A-Za-z_]\w*(?:\s*\[\s*\w+\s*\])*(?:\s*=[^;{}]+)?;[ \t]*(?:\n|$)");
    let mut at = find_nl(clean, part.opening).map_or(0, |p| p + 1);
    let mut last = None;
    while at != 0 && at < part.end {
        let Some(hit) = declaration.match_at(clean, at) else {
            if matches!(clean.get(at), Some('\n' | ' ' | '\t')) {
                // Python slices `clean[at:clean.find('\n', at)]`, an end of -1 when no newline follows.
                let nl = find_nl(clean, at);
                let stop = nl.map_or(clean.len().saturating_sub(1), |p| p);
                if strip(slice(clean, at, stop)).is_empty() {
                    at = nl.map_or(0, |p| p + 1);
                    continue;
                }
            }
            break;
        };
        let e = hit[1].unwrap();
        last = Some(if clean[e - 1] == '\n' { e } else { e + 1 });
        at = e;
    }
    last
}

fn late_stores(clean: &[char], part: &View, var: &[char], after: usize) -> Vec<Store> {
    let mut found = vec![];
    let tail_re = re(&format!(r"\s*\)\s*\[\s*({NUMBER})\s*\]\s*=\s*{}\s*;", esc(var)));
    for hit in re(r"\(\s*\*\s*\(").find_all(slice(clean, part.opening, part.end)) {
        let start = part.opening + hit[0].unwrap();
        if start < after {
            continue;
        }
        let inner = part.opening + hit[1].unwrap() - 1;
        let Some(stop) = close(clean, inner, '(', ')').filter(|&s| s != 0) else { continue };
        if let Some(tail) = tail_re.match_at(&clean[stop..], 0) {
            found.push((start, stop + tail[1].unwrap(), (inner, stop), clean[stop + tail[2].unwrap()..stop + tail[3].unwrap()].to_vec()));
        }
    }
    found
}

fn loaded_from(clean: &[char], part: &View, before: usize, var: &[char], ptr: &[char], k: &[char]) -> bool {
    let text = slice(clean, part.opening, before);
    re(&format!(
        r"\b{}\s*=\s*(?:\(\s*[su](?:8|16|32)\s*\)\s*)?{}\s*\[\s*{}\s*\]\s*;",
        esc(var),
        esc(ptr),
        esc(k)
    ))
    .search(text, 0)
    .is_some()
}

fn indent(source: &[char], at: usize) -> Text {
    let start = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    source[start..at].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

fn weight_edits(source: &[char], store: &Store, value: &[char], ladder: usize) -> Vec<(usize, usize, Text)> {
    let (start, end, (inner, stop), k) = store;
    let pointer: String = source[*inner..*stop].iter().collect();
    let (k, value): (String, String) = (k.iter().collect(), value.iter().collect());
    let wrapped = format!("{}{POINTER}[{k}] = {value};{}", "do { ".repeat(ladder), " } while (0);".repeat(ladder));
    vec![(*start, *end, cs(&format!("{POINTER} = *{pointer}; {wrapped}")))]
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let where_ = declared_end(clean, &part);
    let Some(where_) = where_ else { return vec![] };
    if contains(clean, POINTER) || contains(clean, COPY) {
        return vec![];
    }
    let mut result: Vec<(String, Text)> = vec![];
    let sum = re(&format!(
        r"({})\s*\[\s*({NUMBER})\s*\]\s*=\s*\(u8\)\s*\(\s*\(\s*\(u8\)\s*({})\s*\)(\s*\+[^;]*)\)\s*;",
        IDENT, IDENT
    ));
    for hit in finditer(&sum, clean, part.opening, part.end) {
        let g = |k: usize| &clean[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()];
        let (ptr, k, var, rest) = (g(1), g(2), g(3), g(4));
        if !loaded_from(clean, &part, hit[0].unwrap(), var, ptr, k) {
            continue;
        }
        let mut copy = var.to_vec();
        copy.extend(cs(COPY));
        if contains(clean, &copy.iter().collect::<String>()) {
            continue;
        }
        let stores = late_stores(clean, &part, var, hit[1].unwrap());
        if stores.len() != 1 {
            continue;
        }
        let ind: String = indent(source, hit[0].unwrap()).iter().collect();
        let s = |t: &[char]| -> String { t.iter().collect() };
        let (copy_s, var_s, ptr_s, k_s, rest_s) = (s(&copy), s(var), s(ptr), s(k), s(rest));
        let reread = format!("{ptr_s}[{k_s}] = (u8) ({ptr_s}[{k_s}]{rest_s});");
        let sum_edit = (hit[0].unwrap(), hit[1].unwrap(), cs(&format!("{copy_s} = {var_s};\n{ind}{reread}")));
        let late = &stores[0];
        let mut plain = vec![sum_edit.clone()];
        let mut t = source[late.0..(late.2).1].to_vec();
        t.extend(cs(&format!(")[{}] = {copy_s};", s(&late.3))));
        plain.push((late.0, late.1, t));
        plain.push((where_, where_, cs(&format!("  u8 {copy_s};\n"))));
        result.push((REREAD.to_string(), edit(source, &plain)));
        for ladder in [2, 3] {
            let mut weighted = vec![sum_edit.clone()];
            weighted.extend(weight_edits(source, late, &copy, ladder));
            weighted.push((where_, where_, cs(&format!("  u8 {copy_s};\n"))));
            weighted.push((where_, where_, cs(&format!("  u8 *{POINTER};\n"))));
            result.push((FAMILY.to_string(), edit(source, &weighted)));
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    result.extend(weight_only(source, clean, &part, where_));
    result.extend(shifted(source, clean, &part));
    let mut combined = vec![];
    for (family, text) in result.clone() {
        if family == FAMILY {
            for revised in variants_shift(&text, name) {
                combined.push((FAMILY.to_string(), revised));
            }
        }
    }
    result.extend(combined);
    result.truncate(LIMIT * 2);
    result
}

fn weight_only(source: &[char], clean: &[char], part: &View, where_: usize) -> Vec<(String, Text)> {
    let mut result = vec![];
    let tail_re = re(&format!(r"\s*\)\s*\[\s*({NUMBER})\s*\]\s*=\s*({IDENT})\s*;"));
    for hit in re(r"\(\s*\*\s*\(").find_all(slice(clean, part.opening, part.end)) {
        let start = part.opening + hit[0].unwrap();
        let inner = part.opening + hit[1].unwrap() - 1;
        let Some(stop) = close(clean, inner, '(', ')').filter(|&s| s != 0) else { continue };
        let Some(tail) = tail_re.match_at(&clean[stop..], 0) else { continue };
        let value = clean[stop + tail[4].unwrap()..stop + tail[5].unwrap()].to_vec();
        if value == cs("0") || value == cs("NULL") {
            continue;
        }
        if contains(clean, POINTER) {
            return vec![];
        }
        let store: Store = (start, stop + tail[1].unwrap(), (inner, stop), clean[stop + tail[2].unwrap()..stop + tail[3].unwrap()].to_vec());
        let mut edits = weight_edits(source, &store, &value, 2);
        edits.push((where_, where_, cs(&format!("  u8 *{POINTER};\n"))));
        result.push((WEIGHT.to_string(), edit(source, &edits)));
        if result.len() >= 4 {
            break;
        }
    }
    result
}

fn shifted(source: &[char], clean: &[char], part: &View) -> Vec<(String, Text)> {
    let mut result = vec![];
    let re_s: Regex = re(&format!(
        r"(?<![\w\]\)])({IDENT})\s*\[\s*\(\s*({IDENT})\s*\*\s*([248]|16)\s*\)\s*\+\s*({NUMBER})\s*\]"
    ));
    for hit in finditer(&re_s, clean, part.opening, part.end) {
        let g = |k: usize| -> String { clean[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()].iter().collect() };
        let bits = match g(3).as_str() {
            "2" => 1,
            "4" => 2,
            "8" => 3,
            _ => 4,
        };
        let text = format!("({} + ({}<<{bits}))[{}]", g(1), g(2), g(4));
        result.push((SHIFT.to_string(), edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), cs(&text))])));
        if result.len() >= 4 {
            break;
        }
    }
    result
}

/// `variants_shift(source, name)`: the shifted-base form on top of another child.
pub fn variants_shift(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    shifted(source, &part.clean, &part).into_iter().take(2).map(|(_, t)| t).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_copy_split_weight.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "byte_copy_split_weight.variants_shift" => {
            let r = variants_shift(&text(a[0]), &text(a[1]));
            Some(list(&r, |t| s(t)))
        }
        _ => None,
    }
}
