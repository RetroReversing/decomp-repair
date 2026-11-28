//! exit_run_outline.py: a run that ends the function early, written after the function's end behind a label.
use super::arm_block_support::{brace_pairs, statements};
use super::csource::{strip, sub};
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{re, rstrip, slice};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "exit_run_outline";
const LIMIT: usize = 6;

fn declaration() -> crate::pyre::Regex {
    re(&format!(
        r"(?:\A|[;{{}}])\s*(?:(?:const|volatile|static|register|unsigned|signed|struct|union)\s+)*(?!return\b|goto\b|else\b){IDENT}(?:\s+|\s*\*+\s*)({IDENT})\s*(?=[=;\[,])"
    ))
}

/// `_runs(clean, opening, closing)`: the `(start, end)` runs to move out of the block `clean[opening:closing]`.
fn runs(clean: &[char], opening: usize, closing: usize) -> Option<Vec<(usize, usize)>> {
    let mut out = vec![];
    let spans = statements(clean, opening as isize + 1, closing as isize)?;
    let ret = re(r"return\b[^;{}]*;\Z");
    let Some(last) = spans.last() else { return Some(out) };
    if ret.match_at(slice(clean, last.0, last.1), 0).is_none() {
        return Some(out);
    }
    let before = rstrip(slice(clean, 0, opening));
    if spans.len() > 1 && before.last() == Some(&')') {
        out.push((spans[0].0, last.1));
    }
    let if_re = re(r"if\b");
    let mut index = spans.len() as isize - 2;
    while index > 0 {
        let i = index as usize;
        if clean[spans[i - 1].1 - 1] == '}' && if_re.match_at(&clean[spans[i - 1].0..], 0).is_some() {
            out.push((spans[i].0, last.1));
            break;
        }
        index -= 1;
    }
    Some(out)
}

/// `variants(source, name)`. `None`: the statement scanner handed back (never for a function `view` accepts).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let (clean, opening) = (&part.clean, part.opening);
    let pairs = match brace_pairs(clean, opening as isize, part.end as isize)? {
        Some(p) if !p.is_empty() => p,
        _ => return Some(vec![]),
    };
    let Some(&(_, end)) = pairs.iter().find(|p| p.0 == opening) else { return Some(vec![]) };
    let mut blocks: Vec<(usize, usize)> = pairs.iter().copied().filter(|p| p.0 != opening).collect();
    blocks.sort();
    let void = re(&format!(r"\bvoid\s+{}\s*\(", escape(name).iter().collect::<String>())).search(slice(clean, 0, opening), 0).is_some();
    let top = statements(clean, opening as isize + 1, end as isize)?;
    if top.is_empty() {
        return Some(vec![]);
    }
    let returns = slice(clean, top[top.len() - 1].0, top[top.len() - 1].1).starts_with(&cs("return"));
    if !returns && !void {
        return Some(vec![]);
    }
    let (mut label, mut number) = ("repair_exit".to_string(), 1);
    while re(&format!(r"\b{label}\b")).search(clean, 0).is_some() {
        number += 1;
        label = format!("repair_exit{number}");
    }
    let word = re(r"\b(?:case|default|break|continue)\b");
    let lab = re(r"(?:\A|[;{}])\s*[A-Za-z_]\w*\s*:(?!:)");
    let decl = declaration();
    let ident = re(IDENT);
    let junk = re(r"[\s{};]|\breturn\b");
    let mut found: Vec<(String, Text)> = vec![];
    for &(start, close) in &blocks {
        for (first, last) in runs(clean, start, close)? {
            let run = slice(clean, first, last);
            if word.search(run, 0).is_some() || lab.search(run, 0).is_some() || run.iter().filter(|&&c| c == ';').count() < 2 {
                continue;
            }
            let around: Vec<(usize, usize)> = blocks.iter().copied().filter(|&(a, b)| a < first && b >= last).collect();
            let outermost = around.iter().min()?.1;
            if sub(&junk, slice(clean, outermost + 1, end), &[]).is_empty() {
                continue;
            }
            let mut hidden: BTreeSet<Text> = BTreeSet::new();
            for &(a, _) in &around {
                let region = slice(clean, a, first);
                for m in decl.find_all(region) {
                    hidden.insert(region[m[2].unwrap()..m[3].unwrap()].to_vec());
                }
            }
            if ident.find_all(run).iter().any(|m| hidden.contains(&run[m[0].unwrap()..m[1].unwrap()])) {
                continue;
            }
            let mut semi = vec![';'];
            semi.extend_from_slice(run);
            if decl.search(&semi, 0).is_some() {
                continue;
            }
            let mut tail: Text = if returns { vec![] } else { cs("    return;\n") };
            tail.extend(cs(&format!("{label}:\n    ")));
            tail.extend_from_slice(strip(slice(source, first, last)));
            tail.push('\n');
            let mut body = slice(source, 0, first).to_vec();
            body.extend(cs(&format!("goto {label};")));
            body.extend_from_slice(slice(source, last, end));
            let mut child = rstrip(&body).to_vec();
            child.push('\n');
            child.extend(tail);
            child.extend_from_slice(&source[end.min(source.len())..]);
            found.push((FAMILY.to_string(), child));
            if found.len() == LIMIT {
                return Some(found);
            }
        }
    }
    Some(found)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave7_i_util::answer;
    match name {
        "exit_run_outline.variants" => Some(answer(variants(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
