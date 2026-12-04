//! join_store_into_leaves.py: the store after an `if`/`else` tree, written at the end of every branch that reaches it.
//! Complete for every argument.
use super::arm_block_support::{arm_chain, brace_pairs, statements};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::{rfind_ch, strip, sub};
use super::{cs, escape};
use std::collections::HashMap;

const FAMILY: &str = "join_store_into_leaves";
const LIMIT: usize = 12;

type Span = (usize, usize);

fn stmts(clean: &[char], lo: usize, hi: usize) -> Vec<Span> {
    statements(clean, lo as isize, hi as isize).unwrap_or_default()
}

fn exit_re() -> crate::pyre::Regex {
    re(r"(?:return\b[^;]*|goto\s+\w+|break|continue)\s*;\Z")
}

fn tree(clean: &[char], closes: &HashMap<usize, usize>, span: Span) -> Option<Vec<Span>> {
    let (start, end) = span;
    if re(r"if\b").match_at(slice(clean, start, end), 0).is_none() || clean.get(end.wrapping_sub(1)) != Some(&'}') {
        return None;
    }
    arm_chain(clean, closes, end - 1).filter(|v| !v.is_empty())
}

fn leaves(clean: &[char], closes: &HashMap<usize, usize>, block: Span, exit: &crate::pyre::Regex) -> (Vec<usize>, Vec<Span>) {
    let (opening, closing) = block;
    let inner = stmts(clean, opening + 1, closing);
    if let Some(&last) = inner.last() {
        if let Some(nested) = tree(clean, closes, last) {
            let (mut ends, mut passed) = (vec![], vec![block]);
            for child in nested {
                let (more, seen) = leaves(clean, closes, child, exit);
                ends.extend(more);
                passed.extend(seen);
            }
            return (ends, passed);
        }
        if exit.match_at(slice(clean, last.0, last.1), 0).is_some() {
            return (vec![], vec![block]);
        }
    }
    (vec![closing], vec![block])
}

fn declares(text: &[char], names: &[Vec<char>]) -> bool {
    names.iter().any(|w| {
        let e: String = escape(w).iter().collect();
        re(&format!(r"\b(?!(?:return|else|do)\b)[A-Za-z_]\w*[\s*]+{e}\s*(?=[=;\[,])")).search(text, 0).is_some()
    })
}

fn appended(source: &[char], closing: usize, statement: &[char]) -> Edit {
    let line = rfind_ch(source, '\n', 0, closing).map_or(0, |p| p + 1);
    if !strip(&source[line..closing]).is_empty() {
        let mut t = vec![' '];
        t.extend_from_slice(statement);
        t.push(' ');
        return (closing, closing, t);
    }
    let mut t = source[line..closing].to_vec();
    t.extend(cs("    "));
    t.extend_from_slice(statement);
    t.push('\n');
    (line, line, t)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize)? {
        Some(p) => p,
        None => return Some(vec![]),
    };
    let closes: HashMap<usize, usize> = pairs.iter().map(|&(o, c)| (c, o)).collect();
    let assign = re(r"[^;{}]*(?:[^=!<>]=(?!=)|<<=|>>=)[^;{}]*;\Z");
    let call = re(r"\b(?!(?:if|while|for|switch|return|sizeof)\b)[A-Za-z_]\w*\s*\(");
    let cast = re(r"\(\s*(?:(?:unsigned|signed|const|volatile|struct)\s+)*[A-Za-z_]\w*\s*\**\s*\)");
    let other = re(
        r"(?:if|for|while|do|switch|return|goto|break|continue|case|default)\b|[A-Za-z_]\w*\s*:(?!:)|[A-Za-z_]\w*(?:\s+|\s*\*+\s*(?=[A-Za-z_]\w*\s*=))\**\s*[A-Za-z_]",
    );
    let exit = exit_re();
    let idents = re(r"(?<![.\w>])[A-Za-z_]\w*");
    let mut out: Vec<(String, Vec<char>)> = vec![];
    let mut sorted = pairs.clone();
    sorted.sort();
    for (opening, closing) in sorted {
        let found = stmts(clean, opening + 1, closing);
        for w in found.windows(2) {
            let (tr, store) = (w[0], w[1]);
            let text = slice(clean, store.0, store.1);
            if assign.match_at(text, 0).is_none() || other.match_at(text, 0).is_some() {
                continue;
            }
            let uncast = sub(&cast, &cs(" "), text, 0);
            if call.search(&uncast, 0).is_some() {
                continue;
            }
            let Some(arms) = tree(clean, &closes, tr) else { continue };
            if !strip(slice(clean, tr.1, store.0)).is_empty() {
                continue;
            }
            let mut names: Vec<Vec<char>> = vec![];
            for m in idents.find_all(&uncast) {
                let n = uncast[m[0].unwrap()..m[1].unwrap()].to_vec();
                if !names.contains(&n) {
                    names.push(n);
                }
            }
            let (mut deep, mut passed) = (vec![], vec![]);
            for &arm in &arms {
                let (ends, seen) = leaves(clean, &closes, arm, &exit);
                deep.extend(ends);
                passed.extend(seen);
            }
            let mut joined: Vec<char> = vec![];
            for (i, &(a, b)) in passed.iter().enumerate() {
                if i > 0 {
                    joined.push(' ');
                }
                joined.extend_from_slice(slice(clean, a, b));
            }
            if declares(&joined, &names) {
                continue;
            }
            let shallow: Vec<usize> = arms
                .iter()
                .filter(|&&(a, b)| {
                    let inner = stmts(clean, a + 1, b);
                    match inner.last() {
                        None => true,
                        Some(&l) => exit.match_at(slice(clean, l.0, l.1), 0).is_none(),
                    }
                })
                .map(|&(_, b)| b)
                .collect();
            let statement = slice(source, store.0, store.1).to_vec();
            let line = rfind_ch(source, '\n', 0, store.0).map_or(0, |p| p + 1);
            let after = store.1;
            let removal: Edit = if strip(&source[line..store.0]).is_empty() && source.get(after) == Some(&'\n') {
                (line, after + 1, vec![])
            } else {
                (store.0, after, vec![])
            };
            let choices: Vec<&Vec<usize>> = if deep == shallow { vec![&deep] } else { vec![&deep, &shallow] };
            for ends in choices {
                if ends.is_empty() {
                    continue;
                }
                let mut wrapped = cs("do { ");
                wrapped.extend_from_slice(&statement);
                wrapped.extend(cs(" } while (0);"));
                for copy in [wrapped, statement.clone()] {
                    let mut changes: Vec<Edit> = ends.iter().map(|&e| appended(source, e, &copy)).collect();
                    changes.push(removal.clone());
                    out.push((FAMILY.to_string(), edit(source, &changes)));
                }
            }
            if out.len() >= LIMIT {
                out.truncate(LIMIT);
                return Some(out);
            }
        }
    }
    let _ = finditer;
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_store_into_leaves.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
