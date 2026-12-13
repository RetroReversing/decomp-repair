//! shared_sum_local.py: one local for a sum a block computes three times, set once before its first use.
//! Complete for every argument.
use super::arm_block_support::{brace_pairs, local_declaration, statements, IDENT, NUMBER};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, slice, slice_from, Edit};
use super::wave3_m_util::{find_ch, grp, lstrip, rfind_ch, rstrip, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "shared_sum_local";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn leading_blanks(t: &[char]) -> &[char] {
    let n = t.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    &t[..n]
}

/// `_sites(text, base)`: `(start, end, var, number)` of each qualifying use in `text`.
fn sites_of(text: &[char], base: usize) -> Vec<(usize, usize, Text, Text)> {
    let sum = re(&format!(r"(?P<open>\(\s*)?(?<![\w.>\]])(?P<var>{IDENT})\s*\+\s*(?P<number>{NUMBER})(?![\w.])(?P<close>\s*\))?"));
    let assigned = re(r"[^=!<>+\-*/|&^]=$");
    let mut found = vec![];
    for hit in sum.find_all(text) {
        let (s, e) = span(&hit, 0);
        let before = rstrip(&text[..s]);
        let after = lstrip(&text[e..]);
        let (open, close) = (hit[2].is_some(), hit[8].is_some());
        let var = grp(text, &hit, 2).unwrap().to_vec();
        let number = grp(text, &hit, 3).unwrap().to_vec();
        if open && close {
            found.push((base + s, base + e, var, number));
        } else if !open && !close && assigned.search(before, 0).is_some() && after.first() == Some(&';') {
            found.push((base + s, base + e, var, number));
        }
    }
    found
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(Some(mut pairs)) = brace_pairs(clean, part.opening as isize, part.end as isize) else { return vec![] };
    if pairs.is_empty() {
        return vec![];
    }
    pairs.sort();
    let mut out: Vec<(Text, Text)> = vec![];
    for (block_open, block_close) in pairs {
        let Some(units) = statements(clean, block_open as isize + 1, block_close as isize) else { continue };
        let mut uses: Vec<((Text, Text), Vec<(usize, usize, usize)>)> = vec![];
        for (index, &(start, end)) in units.iter().enumerate() {
            let text = slice(clean, start, end);
            if text.contains(&'{') {
                continue;
            }
            for (a, b, var, number) in sites_of(text, start) {
                let key = (var, number);
                match uses.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, v)) => v.push((index, a, b)),
                    None => uses.push((key, vec![(index, a, b)])),
                }
            }
        }
        for ((var, number), sites) in &uses {
            if sites.len() < 3 {
                continue;
            }
            let Some(declared) = local_declaration(clean, part.opening, var) else { continue };
            let ty = st(&declared.0);
            if !declared.1.is_empty() || ["f32", "f64", "float", "double"].contains(&ty.as_str()) {
                continue;
            }
            let (first, last) = (sites[0].0, sites[sites.len() - 1].0);
            let mut span_text: Text = vec![];
            for i in first..=last {
                if i > first {
                    span_text.push(' ');
                }
                span_text.extend_from_slice(slice(clean, units[i].0, units[i].1));
            }
            let v = st(&escape(var));
            if re(&format!(r"(?&)\s*{v}\b")).search(slice(clean, part.opening, part.end), 0).is_some() {
                continue;
            }
            if re(&format!(r"(?<![\w.>]){v}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{v}\b|{v}\s*(?:\+\+|--)")).search(&span_text, 0).is_some() {
                continue;
            }
            let fresh = format!("{}_sum", st(var));
            if re(&format!(r"\b{fresh}\b")).search(clean, 0).is_some() {
                continue;
            }
            let mut edits: Vec<Edit> = sites.iter().map(|&(_, a, b)| (a, b, cs(&fresh))).collect();
            let at = units[first].0;
            let line = rfind_ch(source, '\n', 0, at).map_or(0, |p| p + 1);
            let indent = st(leading_blanks(slice_from(source, line)));
            edits.push((line, line, cs(&format!("{indent}{fresh} = {} + {};\n", st(var), st(number)))));
            let nl = find_ch(clean, '\n', part.opening, clean.len()).map_or(0, |p| p + 1);
            let bi = leading_blanks(slice_from(source, nl));
            let body_indent = if bi.is_empty() { "  ".to_string() } else { st(bi) };
            edits.push((nl, nl, cs(&format!("{body_indent}{ty} {fresh};\n"))));
            let text = edit(source, &edits);
            if text != source {
                let item = (cs(FAMILY), text);
                if !out.contains(&item) {
                    out.push(item);
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_sum_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
