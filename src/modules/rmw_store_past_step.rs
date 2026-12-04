//! rmw_store_past_step.py: an array element's compound update (`H[x] += 1;`) staged through a temporary, its store
//! after the next counter step.
use super::integer_repair_support::{edit, view, INTEGER};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

const FAMILY: &str = "rmw_store_past_step";
const LIMIT: usize = 24;

fn collapse(t: &[char]) -> Vec<char> {
    let mut out = vec![];
    let mut prev = false;
    for &c in t {
        if py_isspace(c) {
            if !prev {
                out.push(' ');
            }
            prev = true;
        } else {
            out.push(c);
            prev = false;
        }
    }
    out
}

/// `_element_type(text, base)`: the integer element type `base` is declared with, or `None` when not exactly one.
fn element_type(text: &[char], base: &[char]) -> Option<Vec<char>> {
    let b: String = escape(base).iter().collect();
    let pat = re(&format!(r"\b({INTEGER})\s*(\*\s*)?{b}\s*(\[)?"));
    let mut types: BTreeSet<Vec<char>> = BTreeSet::new();
    for m in pat.find_all(text) {
        if m[4].is_some() || m[6].is_some() {
            types.insert(collapse(group(text, &m, 1)));
        }
    }
    if types.len() == 1 { types.into_iter().next() } else { None }
}

/// `_fresh(text, stem)`.
fn fresh(text: &[char], stem: &str) -> String {
    let (mut name, mut n) = (stem.to_string(), 1);
    while re(&format!(r"\b{name}\b")).search(text, 0).is_some() {
        n += 1;
        name = format!("{stem}{n}");
    }
    name
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    if re(r"\bvolatile\b").search(slice(clean, lo, hi), 0).is_some() {
        return vec![];
    }
    let update_re = re_m(r"^([ \t]*)([A-Za-z_]\w*)\[([^\[\];]+)\]\s*([-+&|^])=\s*([^;]+);[ \t]*\n");
    let step_re = re(r"[ \t]*(?:([A-Za-z_]\w*)\s*(?:\+\+|--)|(?:\+\+|--)\s*([A-Za-z_]\w*)|([A-Za-z_]\w*)\s*[-+]=\s*(?:0[xX][0-9a-fA-F]+|\d+)[uU]?)\s*;[ \t]*\n");
    let ident = re(r"[A-Za-z_]\w*");
    let word = re(r"\w+\Z");
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for update in finditer(&update_re, clean, lo, hi) {
        let (indent, base, op) = (group(clean, &update, 1), group(clean, &update, 2), group(clean, &update, 4));
        let mut ctx = slice(clean, 0, hi).to_vec();
        ctx.push('\n');
        ctx.extend_from_slice(header);
        let Some(ttype) = element_type(&ctx, base) else { continue };
        let whole = group(clean, &update, 0);
        let mentioned: BTreeSet<Vec<char>> = ident.find_all(whole).iter().map(|m| group(whole, m, 0).to_vec()).collect();
        let mut steps: Vec<Vec<Option<usize>>> = vec![];
        let mut at = update[1].unwrap();
        while steps.len() < 2 {
            let Some(step) = step_re.match_at(clean, at) else { break };
            let nm = (1..=3).find(|&g| step[2 * g].is_some()).map(|g| group(clean, &step, g)).unwrap();
            if mentioned.contains(nm) {
                break;
            }
            at = step[1].unwrap();
            steps.push(step);
        }
        let temp = fresh(clean, "hv");
        let src = |g: usize| -> Vec<char> {
            let (a, b) = span(&update, g);
            super::csource::strip(slice(source, a, b)).to_vec()
        };
        let s = |v: &[char]| -> String { v.iter().collect() };
        let lval = format!("{}[{}]", s(base), s(&src(3)));
        let operand = if word.match_at(&src(5), 0).is_some() { s(&src(5)) } else { format!("({})", s(&src(5))) };
        let (indent, op) = (s(indent), s(op));
        for count in 1..=steps.len() {
            let moved: Vec<String> = steps[..count].iter().map(|st| s(super::csource::strip(slice(source, st[0].unwrap(), st[1].unwrap())))).collect();
            let moved = moved.join(" ");
            let end = steps[count - 1][1].unwrap();
            let t = s(&ttype);
            let before = format!("{indent}{{ {t} {temp} = {lval} {op} {operand}; {moved} {lval} = {temp}; }}\n");
            let after = format!("{indent}{{ {t} {temp} = {lval}; {moved} {lval} = {temp} {op} {operand}; }}\n");
            for text in [before, after] {
                let tx: Vec<char> = text.chars().collect();
                out.push((cs(FAMILY), edit(source, &[(update[0].unwrap(), end, tx)])));
            }
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "rmw_store_past_step.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
