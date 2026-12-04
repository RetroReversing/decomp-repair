//! chain_arm_check_goto.py: two arms of one `if` chain that end alike, one of them jumping into the other's ending.
//! Public: [`variants`]`(source, name)` (`[(family, text)]`). Complete for every argument.
use super::csource::blank;
use super::goto_structure_repairs::{paths, Arena, Part, TI};
use super::one_goto_run_copy::{body, declares};
use super::pattern_repairs::{re, slice};
use super::wave21a_util::{collapse, dedup, Text};
use super::cs;
use std::collections::BTreeSet;

pub const FAMILY: &str = "chain_arm_check_goto";
pub const LIMIT: usize = 8;
pub const MAX_ARMS: usize = 12;
/// Statements.
pub const MAX_ENDING: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

fn idents(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `_chain(head)`: the arm blocks of an `if` chain, in order.
fn chain(a: &Arena, head: usize) -> Vec<Part> {
    let mut arms: Vec<Part> = vec![];
    let mut node = Some(head);
    while let Some(n) = node {
        arms.push(a.sts[n].then.clone().unwrap());
        node = None;
        if let Some(other) = &a.sts[n].other {
            let stmts = &a.lists[other.list];
            if stmts.len() == 1 && a.sts[stmts[0]].kind == "if" {
                node = Some(stmts[0]);
            } else {
                arms.push(other.clone());
            }
        }
    }
    arms.into_iter().filter(|p| p.block).take(MAX_ARMS).collect()
}

/// `_chains(stmts)`.
fn chains(a: &Arena, root: usize) -> Vec<Vec<Part>> {
    let mut all: Vec<(usize, Vec<TI>)> = vec![];
    paths(a, root, &[], &mut all);
    let mut nested: BTreeSet<usize> = BTreeSet::new();
    let mut out = vec![];
    for (statement, _) in all {
        if a.sts[statement].kind != "if" || nested.contains(&statement) {
            continue;
        }
        let mut node = statement;
        loop {
            let Some(other) = &a.sts[node].other else { break };
            let stmts = &a.lists[other.list];
            if stmts.len() == 1 && a.sts[stmts[0]].kind == "if" {
                node = stmts[0];
                nested.insert(node);
            } else {
                break;
            }
        }
        out.push(chain(a, statement));
    }
    out
}

fn text_of(clean: &[char], a: &Arena, s: usize) -> Text {
    collapse(slice(clean, a.sts[s].start, a.sts[s].end))
}

/// `_ending(clean, first, second)`: how many last statements two arms share that may be jumped into (0: none worth it).
fn ending(clean: &[char], a: &Arena, first: &Part, second: &Part) -> usize {
    let left = &a.lists[first.list];
    let right = &a.lists[second.list];
    let mut count = 0;
    while count < left.len().min(right.len()).min(MAX_ENDING) {
        let (x, y) = (left[left.len() - 1 - count], right[right.len() - 1 - count]);
        if text_of(clean, a, x) != text_of(clean, a, y) || !a.labels(&[x]).is_empty() || !a.labels(&[y]).is_empty() {
            break;
        }
        if a.walked(&[x]).iter().any(|&(s, _)| a.sts[s].kind == "case" || declares(clean, &a.sts[s])) {
            break;
        }
        count += 1;
    }
    if count == 0 {
        return 0;
    }
    let shared = &left[left.len() - count..];
    let ret = re(r"return\b");
    let jumps = a.walked(shared).iter().any(|&(s, _)| {
        a.sts[s].kind == "goto" || (a.sts[s].kind == "simple" && ret.match_at(slice(clean, a.sts[s].start, a.sts[s].end), 0).is_some())
    });
    if count == 1 && !jumps {
        return 0;
    }
    let names = idents(slice(clean, a.sts[shared[0]].start, a.sts[shared[shared.len() - 1]].end));
    for arm in [first, second] {
        for &statement in &a.lists[arm.list] {
            if declares(clean, &a.sts[statement]) {
                let used = idents(slice(clean, a.sts[statement].start, a.sts[statement].end));
                if names.intersection(&used).next().is_some() {
                    return 0;
                }
            }
        }
    }
    count
}

/// `_jump(source, kept, dropped, count, label)`.
fn jump(source: &[char], a: &Arena, kept: &Part, dropped: &Part, count: usize, label: &str) -> Text {
    let kl = &a.lists[kept.list];
    let dl = &a.lists[dropped.list];
    let target = kl[kl.len() - count];
    let gone = &dl[dl.len() - count..];
    let mut edits: Vec<(usize, usize, Text)> = vec![
        (a.sts[gone[0]].start, a.sts[gone[gone.len() - 1]].end, cs(&format!("goto {label};"))),
        (a.sts[target].start, a.sts[target].start, cs(&format!("{label}: "))),
    ];
    edits.sort();
    let mut source = source.to_vec();
    for (start, end, replacement) in edits.into_iter().rev() {
        let mut out = source[..start].to_vec();
        out.extend(replacement);
        out.extend_from_slice(&source[end.min(source.len())..]);
        source = out;
    }
    source
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    let Some((clean, a, root)) = body(source, name) else { return vec![] };
    let used = idents(&blank(source));
    let label = (0..=used.len()).map(|i| format!("check_{i}")).find(|l| !used.contains(&cs(l))).unwrap();
    let mut pairs: Vec<(Part, Part, usize)> = vec![];
    for arms in chains(&a, root) {
        for i in 0..arms.len() {
            for j in i + 1..arms.len() {
                let count = ending(&clean, &a, &arms[i], &arms[j]);
                if count > 0 {
                    pairs.push((arms[i].clone(), arms[j].clone(), count));
                }
            }
        }
    }
    let mut children: Vec<Text> = pairs.iter().map(|(f, s, c)| jump(source, &a, f, s, *c, &label)).collect();
    children.extend(pairs.iter().map(|(f, s, c)| jump(source, &a, s, f, *c, &label)));
    dedup(children).into_iter().take(LIMIT).map(|t| (FAMILY, t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "chain_arm_check_goto.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(super::wave21a_util::encode(&variants(&text(a[0]), &text(a[1]))))
        }
        _ => None,
    }
}
