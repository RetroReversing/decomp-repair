//! constant_index_opaque.py: a constant array index the compiler never folds (a dead two-arm assignment between its set
//! and its first use). Complete for every argument (no keep-Python domain).
use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "constant_index_opaque";
const LIMIT: usize = 4;
const NUMBER: &str = r"(?:0[xX][0-9A-Fa-f]+|[1-9]\d*)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_parameter(part, name)`: the first named parameter of the function.
fn parameter(part: &View, name: &[char]) -> Option<Text> {
    let head_text = &part.clean[..part.opening];
    let heads = re(&format!(r"(?<![\w]){}\s*\(", esc(name))).find_all(head_text);
    let last = heads.last()?;
    let region = &part.clean[last[1].unwrap()..part.opening];
    let inside: &[char] = match region.iter().rposition(|&c| c == ')') {
        Some(p) => &region[..p],
        None => region,
    };
    let word = re(IDENT);
    for piece in inside.split(|&c| c == ',') {
        let words: Vec<Text> = word.find_all(piece).iter().map(|m| piece[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        if words.len() >= 2 && !piece.contains(&'(') && !piece.contains(&'[') {
            return Some(words.last().unwrap().clone());
        }
    }
    None
}

/// `_statement_start(clean, at, opening)`.
fn statement_start(clean: &[char], at: usize, opening: usize) -> usize {
    let mut back: isize = -1;
    for mark in [';', '{', '}'] {
        let hi = at.min(clean.len());
        if let Some(p) = clean[opening.min(hi)..hi].iter().rposition(|&c| c == mark) {
            back = back.max((opening + p) as isize);
        }
    }
    let mut start = (back + 1) as usize;
    while start < clean.len() && crate::scan::py_isspace(clean[start]) {
        start += 1;
    }
    start
}

/// `_indent(source, at)`.
fn indent(source: &[char], at: usize) -> Text {
    let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let n = source[line..at].iter().take_while(|&&c| c == ' ' || c == '\t').count();
    if n == 0 { cs("    ") } else { source[line..line + n].to_vec() }
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let Some(parameter) = parameter(&part, name) else { return vec![] };
    let unused = fresh(source, header, "unused_choice");
    let declare = (opening + 1, opening + 1, cs(&format!("\n    int {unused};")));
    let choice = cs(&format!("{unused} = {} ? 1 : 2;", st(&parameter)));
    let mut out: Vec<(String, Text)> = vec![];
    let set = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*({NUMBER})\s*;"));
    for hit in finditer(&set, clean, opening, end) {
        let var = group(clean, &hit, 1);
        let before = rstrip(&clean[..hit[0].unwrap()]);
        let ok_last = match before.last() {
            None => true,
            Some(c) => ";{}".contains(*c),
        };
        let reads = re(&format!(r"\[\s*{}\s*\]", esc(var))).search(slice(clean, hit[1].unwrap(), end), 0).is_some();
        if !ok_last || !reads {
            continue;
        }
        let mut after: Text = cs("\n");
        after.extend(indent(source, hit[0].unwrap()));
        after.extend_from_slice(&choice);
        out.push((FAMILY.to_string(), edit(source, &[declare.clone(), (hit[1].unwrap(), hit[1].unwrap(), after)])));
        if out.len() >= LIMIT {
            return out;
        }
    }
    let mut uses: Vec<(Text, Vec<Vec<Option<usize>>>)> = vec![];
    let literal = re(&format!(r"\[\s*({NUMBER})\s*\]"));
    let declared = re(r"(?:extern|static|char|short|int|long|float|double|unsigned|signed|struct|union|[us](?:8|16|32|64)|f32|f64)\b");
    for hit in finditer(&literal, clean, opening, end) {
        let start = statement_start(clean, hit[0].unwrap(), opening);
        if declared.match_at(&clean[start..], 0).is_some() {
            continue;
        }
        let k = group(clean, &hit, 1).to_vec();
        match uses.iter_mut().find(|(key, _)| *key == k) {
            Some((_, v)) => v.push(hit),
            None => uses.push((k, vec![hit])),
        }
    }
    let mut order: Vec<usize> = (0..uses.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(uses[i].1.len()));
    for i in order {
        let (value, hits) = &uses[i];
        if hits.len() < 3 || out.len() >= LIMIT {
            continue;
        }
        let index = fresh(source, header, "record_index");
        let at = statement_start(clean, hits[0][0].unwrap(), opening);
        let ind = indent(source, at);
        let mut head: Text = cs(&format!("{index} = "));
        head.extend_from_slice(value);
        head.extend(cs(";\n"));
        head.extend(ind.clone());
        head.extend_from_slice(&choice);
        head.extend(cs("\n"));
        head.extend(ind);
        let mut edits = vec![(opening + 1, opening + 1, cs(&format!("\n    int {index};\n    int {unused};"))), (at, at, head)];
        for h in hits {
            edits.push((h[0].unwrap(), h[1].unwrap(), cs(&format!("[{index}]"))));
        }
        out.push((FAMILY.to_string(), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_index_opaque.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
