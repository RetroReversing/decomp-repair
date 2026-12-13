//! label_entry_initializer_repairs.py: a local initialised before a label that a `goto` from outside the block enters
//! past it, set at the label instead. `variants(source, name)`.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, rstrip};
use super::wave3_m_util::{finditer, find_sub, fullmatch, grp, span};
use super::{cs, rx};
use crate::pyre::Regex;

type Text = Vec<char>;
const FAMILY: &str = "label_entry_initializer";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const NARROW: &str = r"(?:u8|s8|u16|s16|char|short|unsigned\s+char|signed\s+char|unsigned\s+short)";
const NOT_LABELS: [&str; 5] = ["case", "default", "public", "private", "protected"];

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn count(t: &[char], c: char) -> usize {
    t.iter().filter(|&&x| x == c).count()
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_block_start(clean, at, lo)`.
fn block_start(clean: &[char], at: usize, lo: usize) -> Option<usize> {
    let mut depth = 0;
    let mut pos = at as isize - 1;
    while pos >= lo as isize {
        match clean[pos as usize] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    return Some(pos as usize);
                }
                depth -= 1;
            }
            _ => {}
        }
        pos -= 1;
    }
    None
}

/// `text.replace(old, new, 1)`.
fn replace_first(text: &[char], old: &[char], new: &[char]) -> Text {
    match find_sub(text, old, 0) {
        Some(i) => cat(&[&text[..i], new, &text[i + old.len()..]]),
        None => text.to_vec(),
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 {
        return vec![];
    }
    let mut result: Vec<(String, Text)> = vec![];
    let label_re = re(&format!(r"(?m)^([ \t]*)({IDENT}):[ \t]*(?!:)"));
    let decl_re = re(&format!(
        r"(?m)^([ \t]*)((?:(?:const|unsigned|signed|struct|volatile)\s+)*{IDENT}(?:\s*\*+\s*|\s+))({IDENT})\s*=\s*([^;{{}}=\n]+?)\s*;[ \t]*$"
    ));
    let simple = cs(&format!(r"\(?[ \t]*(?:\([^()]*\)\s*)?(?&)?\s*{IDENT}(?:\s*[+-]\s*{NUMBER})?\s*\)?|{NUMBER}"));
    let scale_re = cs(&format!(r"({IDENT})\s*=\s*({IDENT})\s*\*\s*({NUMBER})\s*;"));
    let call = re(&format!(r"{IDENT}\s*\("));
    let q = re(r"\s*(?:\?|:)");
    let region = sl(&clean, opening, end);
    for label in finditer(&label_re, &clean, opening, end) {
        let (lstart, lend) = span(&label, 0);
        let label_name = st(grp(&clean, &label, 2).unwrap());
        if NOT_LABELS.contains(&label_name.as_str()) || q.match_at(sl(&clean, lend, lend + 2), 0).is_some() {
            continue;
        }
        let gotos: Vec<usize> = re(&format!(r"\bgoto\s+{label_name}\s*;")).find_all(region).iter().map(|m| m[0].unwrap()).collect();
        let block = block_start(&clean, lstart, opening + 1);
        let block_end = block.and_then(|b| close(&clean, b, '{', '}'));
        let (Some(block), Some(block_end)) = (block, block_end) else { continue };
        if gotos.is_empty() {
            continue;
        }
        let outside = gotos.iter().filter(|&&g| !(block <= opening + g && opening + g < block_end)).count();
        if outside == 0 || outside != gotos.len() {
            continue;
        }
        let mut moved: Vec<(usize, usize, Text, Text, Text, Text)> = vec![]; // start, end, indent, type, var, rhs
        for d in finditer(&decl_re, &clean, block + 1, lstart) {
            let (ds, de) = span(&d, 0);
            let var = grp(&clean, &d, 3).unwrap();
            let rhs = grp(&clean, &d, 4).unwrap();
            let ty = grp(&clean, &d, 2).unwrap();
            let between = sl(&clean, block + 1, ds);
            let ts = st(strip(ty));
            if ts == "return" || ts == "goto" || ts == "else" || count(between, '{') != count(between, '}') {
                continue;
            }
            let upto = sl(&clean, ds, lstart);
            if count(upto, '{') != count(upto, '}') {
                continue;
            }
            if fullmatch(&[&simple], 0, strip(rhs)).is_none() || call.search(rhs, 0).is_some() {
                continue;
            }
            let v = st(var);
            let word = re(&format!(r"\b{v}\b"));
            if word.search(sl(&clean, de, lstart), 0).is_some() {
                continue;
            }
            if word.search(sl(&clean, lend, block_end), 0).is_none() {
                continue;
            }
            moved.push((ds, de, grp(&clean, &d, 1).unwrap().to_vec(), ty.to_vec(), var.to_vec(), rhs.to_vec()));
        }
        if moved.is_empty() {
            continue;
        }
        let rest_len = clean[lend..].iter().position(|&c| c == '\n').unwrap_or(clean.len() - lend);
        let indent: Text = grp(&clean, &label, 1).unwrap().to_vec();
        let mut pieces: Text = vec![];
        let mut last = 0;
        for (ds, de, dind, ty, var, _) in &moved {
            pieces.extend_from_slice(sl(source, last, *ds));
            let t = rstrip(ty);
            pieces.extend_from_slice(dind);
            pieces.extend_from_slice(t);
            if !t.ends_with(&['*']) {
                pieces.push(' ');
            }
            pieces.extend_from_slice(var);
            pieces.push(';');
            last = *de;
        }
        pieces.extend_from_slice(sl(source, last, lend));
        let sets: Vec<Text> = moved.iter().map(|m| cat(&[&m.4, &cs(" = "), strip(&m.5), &cs(";")])).collect();
        let tail = sl(source, lend + rest_len, source.len());
        let statement = sl(source, lend, lend + rest_len);
        let stm = strip(statement);
        let body: Text = if !stm.is_empty() {
            let mut first = sets[0].clone();
            first.push('\n');
            for s in &sets[1..] {
                first.extend_from_slice(&indent);
                first.extend_from_slice(s);
                first.push('\n');
            }
            first.extend_from_slice(&indent);
            first.extend_from_slice(stm);
            cat(&[&pieces, &first, tail])
        } else {
            let mut j = sets[0].clone();
            for s in &sets[1..] {
                j.push('\n');
                j.extend_from_slice(&indent);
                j.extend_from_slice(s);
            }
            cat(&[&pieces, &cs(" "), &j, tail])
        };
        let mut children = vec![body.clone()];
        let scale = if stm.is_empty() { None } else { fullmatch(&[&scale_re], 0, stm).map(|m| (m, stm)) };
        if let Some((m, stm)) = scale {
            let (lhs, narrow, k) = (grp(stm, &m, 1).unwrap(), grp(stm, &m, 2).unwrap(), grp(stm, &m, 3).unwrap());
            let lo = if opening > 400 { opening - 400 } else { 0 };
            let ns = st(narrow);
            if re(&format!(r"\b{NARROW}\s+{ns}\b")).search(sl(&clean, lo, end), 0).is_some() {
                let wide = format!("{ns}_wide");
                if re(&format!(r"\b{wide}\b")).search(region, 0).is_none() {
                    let old = cat(&[&cs(&label_name), &cs(": "), &sets[0]]);
                    let new = cat(&[&cs(&label_name), &cs(&format!(": {wide} = {ns};\n")), &indent, &sets[0]]);
                    let mut widened = replace_first(&body, &old, &new);
                    let old2 = cat(&[&indent, stm]);
                    let new2 = cat(&[&indent, lhs, &cs(&format!(" = {wide} * ")), k, &cs(";")]);
                    widened = replace_first(&widened, &old2, &new2);
                    // `_declare`: `int WIDE;` as the first line of the block
                    let after = block + 1;
                    let nl = find_sub(&widened, &['\n'], after.min(widened.len()));
                    let cut = nl.map_or(0, |n| n + 1);
                    widened = cat(&[&widened[..cut], &indent, &cs(&format!("int {wide};\n")), &widened[cut..]]);
                    children.push(widened);
                }
            }
        }
        for child in children {
            if child != source && !result.iter().any(|(_, c)| *c == child) {
                result.push((FAMILY.to_string(), child));
            }
        }
    }
    result.truncate(12);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "label_entry_initializer_repairs.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
