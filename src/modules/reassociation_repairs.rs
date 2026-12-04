//! reassociation_repairs.py: an associative chain grouped another way. Complete except where the expression reader raises
//! beyond ParseError (`variants` then returns `None`, the Python answers).
use super::expression_terms::{bare, chain, exact_regrouping, names, parse, regroupings, render, sites, Info, Node, Raise, Types};
use std::collections::{BTreeSet, HashSet};

const FAMILY: &str = "reassociate";
const LIMIT: usize = 48;
const MOST_OPERANDS: usize = 5;
const PER_CHAIN: usize = 10;

fn spine<'a>(node: &'a Node, out: &mut Vec<*const Node>) {
    out.push(node as *const Node);
    for kid in &node.kids {
        let inner = bare(kid);
        if inner.kind == "binary" && inner.op == node.op {
            spine(inner, out);
        }
    }
}

/// `_value_start`: where the assigned value begins, after the first plain `=` outside brackets.
fn value_start(source: &[char], start: usize, end: usize) -> Option<usize> {
    let end = end.min(source.len());
    if start >= end {
        return None;
    }
    let sl = &source[start..end];
    let mut depth = 0i64;
    for (i, &c) in sl.iter().enumerate() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '=' => {
                let prev_bad = i > 0 && "=!<>+-*/%&|^".contains(sl[i - 1]);
                let next_eq = i + 1 < sl.len() && sl[i + 1] == '=';
                if !prev_bad && !next_eq && depth == 0 {
                    return Some(start + i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn walk(node: &Node) -> Vec<&Node> {
    let mut v = vec![];
    node.walk(&mut v);
    v
}

/// `variants(source, name, header, int_bits)`; `None` only where the reader raises beyond ParseError.
pub fn variants(source: &[char], name: &[char], header: &[char], int_bits: Option<i64>) -> Option<Vec<(String, String)>> {
    if !matches!(int_bits, None | Some(32)) {
        return Some(vec![]);
    }
    let types = Types::new(source, name, header);
    if !types.ok {
        return Some(vec![]);
    }
    let typedefs: BTreeSet<String> = types.typedefs.keys().cloned().collect();
    let mut result: Vec<(String, String)> = vec![];
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(source.iter().collect());
    for site in sites(source, &types) {
        if site.kind == "declaration" {
            continue;
        }
        let mut root = parse(source, site.start, site.end, &typedefs).ok()?;
        if root.is_none() {
            if let Some(value) = value_start(source, site.start, site.end) {
                root = parse(source, value, site.end, &typedefs).map_err(|Raise| ()).ok()?;
            }
        }
        let Some(root) = root else { continue };
        let mut covered: HashSet<*const Node> = HashSet::new();
        for node in walk(&root) {
            if node.kind != "binary" || covered.contains(&(node as *const Node)) {
                continue;
            }
            let Some((op, operands, shape)) = chain(node) else { continue };
            let mut sp = vec![];
            spine(node, &mut sp);
            covered.extend(sp);
            if !(3..=MOST_OPERANDS).contains(&operands.len()) || !exact_regrouping(&types, &op, &operands).ok()? {
                continue;
            }
            let volatile = operands.iter().any(|o| {
                names(o).iter().any(|n| types.volatile.contains(n))
                    || walk(o).iter().any(|n| n.kind == "member" && matches!(&n.info, Some(Info::Name(x)) if types.volatile.contains(x)))
            });
            if volatile {
                continue;
            }
            let texts: Vec<String> = operands.iter().map(|o| source[o.start..o.end].iter().collect()).collect();
            let groupings = regroupings(operands.len(), &shape)?;
            let pre: String = source[..node.start].iter().collect();
            let post: String = source[node.end..].iter().collect();
            for g in groupings.iter().take(PER_CHAIN) {
                let text = format!("{pre}{}{post}", render(g, &texts, &op, true)?);
                if seen.insert(text.clone()) {
                    result.push((FAMILY.to_string(), text));
                }
            }
        }
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "reassociation_repairs.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            let bits = match a.get(3) {
                None => None,
                Some(&"none") => None,
                Some(x) => Some(int(x) as i64),
            };
            let r = variants(&text(a[0]), &text(a[1]), &header, bits)?;
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(&t.chars().collect::<Vec<_>>())])))
        }
        _ => None,
    }
}
