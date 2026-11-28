//! compound_pair_swap.py: a float built by an assignment and a compound assignment, with the two operands exchanged.
use super::csource::{blank, find, strip};
use super::integer_repair_support::edit;
use super::pattern_repairs::{finditer, group, re, slice, span, Edit};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "compound_pair_swap";
const LIMIT: usize = 24;
const ID: &str = r"[A-Za-z_]\w*";

fn fullmatch(p: &str, t: &[char]) -> bool {
    re(&format!("(?:{p})\\Z")).match_at(t, 0).is_some()
}

/// `_declared(text)`: the names declared `f32`/`float` (not pointers) in `text`.
fn declared(text: &[char]) -> Vec<Text> {
    let floats = re(r"\b(?:f32|float)\b(?!\s*\*)\s+([^;(){}]*)(?=[;),])");
    let mut out: Vec<Text> = vec![];
    for hit in finditer(&floats, text, 0, text.len()) {
        for part in group(text, &hit, 1).split(|&c| c == ',') {
            let first = part.split(|&c| c == '=').next().unwrap();
            let n = strip(first);
            if fullmatch(ID, n) {
                out.push(n.to_vec());
            }
        }
    }
    out
}

/// `_paren(text)`.
fn paren(text: &[char]) -> Text {
    if fullmatch(r"[\w.]+", text) {
        return text.to_vec();
    }
    let mut v = vec!['('];
    v.extend_from_slice(text);
    v.push(')');
    v
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let region = slice(&clean, sp.0, sp.1);
    if re(r"\bvolatile\b").search(region, 0).is_some() {
        return vec![];
    }
    let Some(opening) = region.iter().position(|&c| c == '{').map(|p| p + sp.0) else { return vec![] };
    let floats = declared(region);
    let pair = re(&format!(
        r"(?<=[;{{}}:])(\s*)({ID})\s*=(?!=)\s*([^;{{}}]+?);(\s*)\2\s*([*+])=\s*([^;{{}}]+?);"
    ));
    let unsafe_re = re(&format!(
        r"\b(?:double|f64)\b|(?<!sizeof){ID}\s*\(|\+\+|--|(?<![=!<>])=(?!=)|[?,]|(?<![\w.])\d+\.\d*(?:[eE][+-]?\d+)?(?![\w.])"
    ));
    let mut pairs: Vec<Edit> = vec![];
    let mut joined: Vec<Edit> = vec![];
    for hit in finditer(&pair, &clean, opening, sp.1) {
        let n = group(&clean, &hit, 2).to_vec();
        let op = group(&clean, &hit, 5).to_vec();
        let operands = [group(&clean, &hit, 3), group(&clean, &hit, 6)];
        let mine = re(&format!(r"(?<![\w.>]){}\b", n.iter().collect::<String>()));
        if !floats.contains(&n) || operands.iter().any(|item| unsafe_re.search(item, 0).is_some() || mine.search(item, 0).is_some()) {
            continue;
        }
        let (xs, xe) = span(&hit, 3);
        let (ys, ye) = span(&hit, 6);
        let x = strip(&source[xs..xe]).to_vec();
        let y = strip(&source[ys..ye]).to_vec();
        let gap = group(&clean, &hit, 4);
        let start = hit[4].unwrap();
        let end = hit[1].unwrap();
        let j = |parts: &[&[char]]| -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() };
        let eq = cs(" = ");
        let sp_ = cs(" ");
        let eqs = cs("= ");
        pairs.push((start, end, j(&[&n, &eq, &y, &cs(";"), gap, &n, &sp_, &op, &eqs, &x, &cs(";")])));
        joined.push((start, end, j(&[&n, &eq, &paren(&y), &sp_, &op, &sp_, &paren(&x), &cs(";")])));
    }
    let mut out: Vec<(Text, Text)> = pairs.iter().map(|it| (cs(FAMILY), edit(source, &[it.clone()]))).collect();
    out.extend(joined.iter().map(|it| (cs(FAMILY), edit(source, &[it.clone()]))));
    if pairs.len() > 1 {
        out.insert(0, (cs(FAMILY), edit(source, &pairs)));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "compound_pair_swap.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
