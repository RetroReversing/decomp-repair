//! commuted_factor.py: the two operands of one `*` or `+` exchanged where the expression is too large for the per-statement
//! swaps. Complete except where the expression reader would raise a non-ParseError exception (`Raise`): then `variants`
//! returns `None` and the Python answers.
use super::expression_terms::{bare, parse, pure, sites, Info, Node, Raise, Types};
use std::collections::BTreeSet;

const FAMILY: &str = "commute_factor";
const LIMIT: usize = 24;

fn precedence(op: &str) -> Option<u8> {
    Some(match op {
        "||" => 1,
        "&&" => 2,
        "|" => 3,
        "^" => 4,
        "&" => 5,
        "==" | "!=" => 6,
        "<" | ">" | "<=" | ">=" => 7,
        "<<" | ">>" => 8,
        "+" | "-" => 9,
        "*" | "/" | "%" => 10,
        _ => return None,
    })
}

fn literal(node: &Node) -> bool {
    let mut n = bare(node);
    while (n.kind == "unary" || n.kind == "cast") && !n.kids.is_empty() {
        n = bare(&n.kids[0]);
    }
    n.kind == "num"
}

fn walk(node: &Node) -> Vec<&Node> {
    let mut v = vec![];
    node.walk(&mut v);
    v
}

fn volatile(node: &Node, types: &Types) -> bool {
    walk(node).iter().any(|n| {
        (n.kind == "id" && types.volatile.contains(&n.op))
            || (n.kind == "member" && matches!(&n.info, Some(Info::Name(x)) if types.volatile.contains(x)))
            || (n.kind == "field" && matches!(&n.info, Some(Info::Words(w)) if w.iter().any(|x| x == "volatile")))
    })
}

fn exchanged(source: &[char], node: &Node) -> Option<String> {
    let (left, right) = (&node.kids[0], &node.kids[1]);
    let first: String = source[right.start..right.end].iter().collect();
    let mut second: String = source[left.start..left.end].iter().collect();
    if left.kind == "binary" && precedence(&left.op)? <= precedence(&node.op)? {
        second = format!("({second})");
    }
    let pre: String = source[..node.start].iter().collect();
    let post: String = source[node.end..].iter().collect();
    Some(format!("{pre}{first} {} {second}{post}", node.op))
}

/// `variants(source, name, header)`; `None` only where the reader raises beyond ParseError.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, String)>> {
    let types = Types::new(source, name, header);
    if !types.ok {
        return Some(vec![]);
    }
    let typedefs: BTreeSet<String> = types.typedefs.keys().cloned().collect();
    let (mut mixed, mut others) = (vec![], vec![]);
    let mut seen: BTreeSet<String> = BTreeSet::new();
    seen.insert(source.iter().collect());
    for site in sites(source, &types) {
        if site.kind == "declaration" {
            continue;
        }
        let root = match parse(source, site.start, site.end, &typedefs) {
            Err(Raise) => return None,
            Ok(None) => continue,
            Ok(Some(r)) => r,
        };
        for node in walk(&root) {
            if node.kind != "binary" || !(node.op == "*" || node.op == "+") {
                continue;
            }
            let (left, right) = (&node.kids[0], &node.kids[1]);
            if !(pure(left) && pure(right)) || literal(left) || literal(right) {
                continue;
            }
            if volatile(left, &types) && volatile(right, &types) {
                continue;
            }
            let child = exchanged(source, node)?;
            if !seen.insert(child.clone()) {
                continue;
            }
            let reads = |n: &Node| ["id", "member", "index", "field"].contains(&bare(n).kind.as_str());
            if reads(left) != reads(right) {
                mixed.push((FAMILY.to_string(), child));
            } else {
                others.push((FAMILY.to_string(), child));
            }
        }
    }
    mixed.extend(others);
    mixed.truncate(LIMIT);
    Some(mixed)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "commuted_factor.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            let r = variants(&text(a[0]), &text(a[1]), &header)?;
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(&t.chars().collect::<Vec<_>>())])))
        }
        _ => None,
    }
}
