//! condition_table_anchor.py: order of a two-flag test table, and empty tests for its missing rows.
use super::integer_repair_support::{edit, view, IDENT, View};
use super::pattern_repairs::{close, finditer, group, re, slice, span};
use super::wave3_m_util::strip;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
const LIMIT: usize = 24;

struct Test {
    start: usize,
    brace: usize,
    end: usize,
    vars: (Text, Text),
    ops: (Text, Text),
    left: Text,
    right: Text,
    depth: isize,
}

fn flag(v: &str, o: &str) -> String {
    format!(r"\(\s*(?:\(\s*unsigned\s*\)\s*)?\(?\s*(?P<{v}>{IDENT})\s*(?P<{o}>==|!=)\s*0\s*\)?\s*\)")
}

/// `tables(part)`: groups of back-to-back two-flag tests at one brace depth.
fn tables(part: &View) -> Vec<Vec<Test>> {
    let clean = &part.clean;
    let test_re = re(&format!(r"\bif\s*\(\s*(?P<left>{})\s*&\s*(?P<right>{})\s*\)\s*\{{", flag("a", "p"), flag("b", "q")));
    let else_re = re(r"\s*else\b");
    let mut tests = vec![];
    for hit in finditer(&test_re, clean, part.opening, part.end) {
        let (hs, he) = span(&hit, 0);
        let Some(end) = close(clean, he - 1, '{', '}') else { continue };
        if end == 0 || else_re.match_at(&clean[end..], 0).is_some() {
            continue;
        }
        let count = |c: char| clean[part.opening.min(hs)..hs].iter().filter(|&&x| x == c).count() as isize;
        tests.push(Test {
            start: hs,
            brace: he - 1,
            end,
            // groups: left1 a2 p3 right4 b5 q6
            vars: (group(clean, &hit, 2).to_vec(), group(clean, &hit, 5).to_vec()),
            ops: (group(clean, &hit, 3).to_vec(), group(clean, &hit, 6).to_vec()),
            left: group(clean, &hit, 1).to_vec(),
            right: group(clean, &hit, 4).to_vec(),
            depth: count('{') - count('}'),
        });
    }
    let mut groups: Vec<Vec<Test>> = vec![];
    let mut current: Vec<Test> = vec![];
    for test in tests {
        let joins = match current.last() {
            Some(last) => {
                let set = |t: &Test| -> BTreeSet<Text> { [t.vars.0.clone(), t.vars.1.clone()].into_iter().collect() };
                test.depth == last.depth && strip(slice(clean, last.end, test.start)).is_empty() && set(&test) == set(last)
            }
            None => false,
        };
        if joins {
            current.push(test);
            continue;
        }
        groups.push(std::mem::take(&mut current));
        current.push(test);
    }
    groups.push(current);
    groups.into_iter().filter(|g| g.len() >= 2).collect()
}

/// `variants(source, name, header='')`: `[(family, new_source)]` without duplicates, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let t = |s: &[char]| s.iter().collect::<String>();
    let mut out: Vec<(Text, Text)> = vec![];
    for group in tables(&part) {
        let point = group[0].start;
        let line = source[..point].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = if strip(&source[line..point]).is_empty() { source[line..point].to_vec() } else { vec![] };
        let ind = t(&indent);
        let (v0, v1) = group[0].vars.clone();
        for (first, second) in [(v0.clone(), v1.clone()), (v1, v0)] {
            let mut reorder: Vec<(usize, usize, Text)> = vec![];
            let mut rows: BTreeSet<(Text, Text)> = BTreeSet::new();
            for test in &group {
                if test.vars.0 != first {
                    reorder.push((test.start, test.brace, cs(&format!("if ({} & {}) ", t(&test.right), t(&test.left)))));
                }
                rows.insert(if test.vars.0 == first { test.ops.clone() } else { (test.ops.1.clone(), test.ops.0.clone()) });
            }
            let mut missing = vec![];
            for p in ["==", "!="] {
                for q in ["==", "!="] {
                    if !rows.contains(&(cs(p), cs(q))) {
                        missing.push((p, q));
                    }
                }
            }
            if !reorder.is_empty() {
                out.push((cs("condition_table_order"), edit(source, &reorder)));
            }
            let anchors: Vec<String> = missing
                .iter()
                .map(|(p, q)| format!("if (({} {p} 0) & ({} {q} 0))\n{ind}{{\n{ind}}}\n{ind}", t(&first), t(&second)))
                .collect();
            let mut chosen_sets: Vec<Vec<&String>> = anchors.iter().map(|a| vec![a]).collect();
            if anchors.len() > 1 {
                chosen_sets.push(anchors.iter().collect());
            }
            for chosen in chosen_sets {
                let text: String = chosen.into_iter().cloned().collect();
                let mut edits = vec![(point, point, cs(&text))];
                edits.extend(reorder.iter().cloned());
                out.push((cs("condition_table_anchor"), edit(source, &edits)));
            }
        }
    }
    let mut seen: Vec<(Text, Text)> = vec![];
    for item in out {
        if !seen.contains(&item) {
            seen.push(item);
        }
    }
    seen.truncate(LIMIT);
    seen
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "condition_table_anchor.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
