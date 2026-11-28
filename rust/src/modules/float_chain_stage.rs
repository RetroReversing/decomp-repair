//! float_chain_stage.py: a float local assigned from a left-leaning chain of binary operations, written one operation per
//! statement. Complete for every argument (the Python never raises).
use super::compound_operand_split::{declared, paren, simple, split, ID};
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::wave3_m_util::strip;
use super::{cs, rx};
use crate::scan::unwrap_parens;

type Text = Vec<char>;
const FAMILY: &str = "float_chain_stage";
const LIMIT: usize = 16;

type Chain = ((Text, char, Text), Vec<(char, Text)>);

fn chain(expr: &[char], name: &[char]) -> Option<Chain> {
    let mut steps: Vec<(char, Text)> = vec![];
    let mut current = unwrap_parens(expr);
    loop {
        let Some((left, op, right)) = split(&current) else { break };
        if !simple(&right, name) { return None; }
        steps.push((op, right));
        current = unwrap_parens(&left);
    }
    if steps.len() < 2 || !(current == name || simple(&current, name)) { return None; }
    steps.reverse();
    let (first_op, first_right) = steps[0].clone();
    Some(((current, first_op, first_right), steps[1..].to_vec()))
}

fn operand(t: &[char]) -> Text { paren(&unwrap_parens(t)) }

fn staged(name: &[char], chain: &Chain, indent: &[char], compound: bool) -> Text {
    let ((left, op, right), rest) = chain;
    let n: String = name.iter().collect();
    let o = |t: &[char]| operand(t).iter().collect::<String>();
    let mut lines = vec![format!("{n} = {} {op} {};", o(left), o(right))];
    for (op, right) in rest {
        lines.push(if compound { format!("{n} {op}= {};", o(right)) } else { format!("{n} = {n} {op} {};", o(right)) });
    }
    let sep = format!("\n{}", indent.iter().collect::<String>());
    cs(&lines.join(&sep))
}

struct Found { start: usize, end: usize, name: Text, chain: Chain, indent: Text }

fn children(clean: &[char], lo: usize, hi: usize, floats: &[Text]) -> Vec<Found> {
    let statement = re(&format!(r"(?<=[;{{}}])(\s*)({ID})\s*=\s*([^;{{}}=]+);"));
    let mut out = vec![];
    for hit in finditer(&statement, clean, lo, hi) {
        let name = group(clean, &hit, 2);
        if !floats.iter().any(|f| f == name) { continue; }
        if let Some(c) = chain(group(clean, &hit, 3), name) {
            let ws = group(clean, &hit, 1);
            let indent = match ws.iter().rposition(|&c| c == '\n') { Some(p) => ws[p + 1..].to_vec(), None => ws.to_vec() };
            out.push(Found { start: span(&hit, 2).0, end: hit[1].unwrap(), name: name.to_vec(), chain: c, indent });
        }
    }
    out.truncate(LIMIT);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0) else { return vec![] };
    if re(r"\bvolatile\b").search(slice(&clean, sp.0, sp.1), 0).is_some() { return vec![]; }
    let ty = rx(&[&cs(r"\b(?:f32|float|f64|double)\b([^;(){}]*);")], 0);
    let floats = declared(slice(&clean, sp.0, sp.1), &ty);
    let found = children(&clean, opening, sp.1, &floats);
    let mut out: Vec<(Text, Text)> = vec![];
    let _ = strip;
    for compound in [false, true] {
        for f in &found {
            let t = [&source[..f.start], &staged(&f.name, &f.chain, &f.indent, compound)[..], &source[f.end..]].concat();
            out.push((cs(FAMILY), t));
        }
        if found.len() > 1 {
            let mut src = source.to_vec();
            for f in found.iter().rev() {
                src = [&src[..f.start], &staged(&f.name, &f.chain, &f.indent, compound)[..], &src[f.end..]].concat();
            }
            out.push((cs(FAMILY), src));
        }
    }
    out.retain(|x| x.1 != source);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_chain_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
