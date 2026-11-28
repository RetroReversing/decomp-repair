//! loop_constant_holder.py: a literal a loop compares twice, held in a counter the function is done with.
//! `variants(source, name)`. `Err(())`: the Python raises (`int(value, 0)` of a decimal literal with a leading zero) and
//! the caller keeps the Python.
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave3_m_util::int0;
use super::{cs, escape};
use crate::scan::py_isspace;

const FAMILY: &str = "loop_constant_holder";
const LIMIT: usize = 12;
const WIDTH: [&str; 9] = ["s32", "u32", "int", "unsigned int", "unsigned", "s16", "u16", "s8", "u8"];

/// The next permutation in lexicographic order (`itertools.permutations` of `range(n)` yields them in this order).
fn next_permutation(p: &mut [usize]) -> bool {
    if p.len() < 2 {
        return false;
    }
    let mut i = p.len() - 1;
    while i > 0 && p[i - 1] >= p[i] {
        i -= 1;
    }
    if i == 0 {
        return false;
    }
    let mut j = p.len() - 1;
    while p[j] <= p[i - 1] {
        j -= 1;
    }
    p.swap(i - 1, j);
    p[i..].reverse();
    true
}

pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(Vec<char>, Vec<char>)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let decls: Vec<_> = locals_for(&part)
        .into_iter()
        .filter(|d| {
            let t: String = d.type_(&part).iter().collect::<String>().split(|c: char| py_isspace(c)).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ");
            WIDTH.contains(&t.as_str())
        })
        .collect();
    let pointer = re_m(&format!(
        r"^([ \t]*)((?:{IDENT}[ \t]+)*{IDENT}[ \t]*\*+)[ \t]*({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*;[ \t]*\n"
    ));
    let loop_rx = re(r"\b(?:do|while|for)\b");
    let compare_rx = re(r"(?:==|!=)\s*(0[xX][0-9a-fA-F]+|\d+)\b");
    let mut result: Vec<(Vec<char>, Vec<char>)> = vec![];
    let scope = slice(clean, part.opening + 1, part.end);
    for (k, _) in scope.iter().enumerate().filter(|(_, c)| **c == '{') {
        let start = part.opening + 1 + k + 1;
        let nl = clean[start - 1..].iter().position(|&c| c == '\n').map(|p| p + start - 1);
        let first_at = nl.map_or(0, |p| p + 1);
        let Some(first) = pointer.match_at(clean, first_at) else { continue };
        let mut pointers = vec![];
        let mut pos = first[0].unwrap();
        while let Some(hit) = pointer.match_at(clean, pos) {
            pos = hit[1].unwrap();
            pointers.push(hit);
        }
        if pointers.len() < 2 {
            continue;
        }
        let Some(end) = close(clean, start - 1, '{', '}') else { continue };
        if pos > end {
            continue;
        }
        let Some(lp) = loop_rx.search(&clean[..end.min(clean.len())], pos) else { continue };
        let mut counts: Vec<(Vec<char>, Vec<Vec<Option<usize>>>)> = vec![];
        for m in finditer(&compare_rx, clean, lp[0].unwrap(), end) {
            let v = group(clean, &m, 1).to_vec();
            match counts.iter_mut().find(|(k, _)| *k == v) {
                Some(e) => e.1.push(m),
                None => counts.push((v, vec![m])),
            }
        }
        let mut constants = vec![];
        for (value, hits) in &counts {
            if hits.len() >= 2 {
                let big_enough = match int0(value)? {
                    Some(n) => n >= 2,
                    None => true,
                };
                if big_enough {
                    constants.push(value.clone());
                }
            }
        }
        constants.truncate(2);
        let last_use = |d: &super::integer_repair_support::Decl| -> isize {
            let w: String = escape(d.name(&part)).iter().collect();
            re(&format!(r"\b{w}\b")).find_all(slice(clean, 0, start)).last().map_or(-1, |m| m[0].unwrap() as isize)
        };
        let mut nearest: Vec<_> = decls.iter().map(|d| (-last_use(d), d)).collect();
        nearest.sort_by_key(|(k, _)| *k);
        for value in &constants {
            for (_, decl) in &nearest {
                let held = decl.name(&part);
                let hw: String = escape(held).iter().collect();
                let word = re(&format!(r"\b{hw}\b"));
                if word.search(slice(clean, part.opening, start), 0).is_none() || word.search(slice(clean, start, end), 0).is_some() {
                    continue;
                }
                if let Some(later) = re(&format!(r"\b{hw}\b[^;]*")).search(slice(clean, end, part.end), 0) {
                    let seg = &slice(clean, end, part.end)[later[0].unwrap()..later[1].unwrap()];
                    if re(&format!(r"\s*{hw}\s*=(?!=)")).match_at(seg, 0).is_none() {
                        continue;
                    }
                }
                let g = |p: &Vec<Option<usize>>, n: usize| -> Vec<char> { group(clean, p, n).to_vec() };
                let indent = g(&pointers[0], 1);
                let mut bare = vec![];
                for p in &pointers {
                    bare.extend(g(p, 1));
                    bare.extend_from_slice(rstrip(&g(p, 2)));
                    bare.extend(g(p, 3));
                    bare.extend(cs(";\n"));
                }
                let mut order: Vec<usize> = (0..pointers.len()).collect();
                for round in 0..6 {
                    if round > 0 && !next_permutation(&mut order) {
                        break;
                    }
                    let mut assigns = vec![];
                    for &i in &order {
                        assigns.extend(g(&pointers[i], 1));
                        assigns.extend(g(&pointers[i], 3));
                        assigns.extend(cs(" = "));
                        assigns.extend(g(&pointers[i], 4));
                        assigns.extend(cs(";\n"));
                    }
                    let mut rep = bare.clone();
                    rep.extend_from_slice(&indent);
                    rep.extend_from_slice(held);
                    rep.extend(cs(" = "));
                    rep.extend_from_slice(value);
                    rep.extend(cs(";\n"));
                    rep.extend(assigns);
                    let mut edits: Vec<Edit> = vec![(pointers[0][0].unwrap(), pos, rep)];
                    let hit_list = &counts.iter().find(|(k, _)| k == value).unwrap().1;
                    for c in hit_list {
                        let (a, b) = span(c, 1);
                        edits.push((a, b, held.to_vec()));
                    }
                    result.push((cs(FAMILY), edit(source, &edits)));
                }
            }
        }
    }
    result.truncate(LIMIT);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_constant_holder.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}
