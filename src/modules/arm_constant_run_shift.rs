//! arm_constant_run_shift.py: move a group of constant assignments to the other end of its run across peer arms.
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
const FAMILY: &str = "arm_constant_run_shift";
const LIMIT: usize = 96;
const LITERAL: &str = r"-?\s*(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d*)?(?:[eE][-+]?\d+)?)[uUlLfF]*";

fn esc(t: &[char]) -> String {
    escape(t).into_iter().collect()
}

fn plain_local(body: &[char], local: &[char]) -> bool {
    let el = esc(local);
    let decl_re = re_m(&format!(
        r"(?:^|[;{{}}])[ \t]*((?:(?!return\b|goto\b|else\b){IDENT}[ \t]+)+)\**[ \t]*(?:{IDENT}[ \t]*,[ \t]*)*{el}[ \t]*(?:[;,]|=)"
    ));
    let Some(declared) = decl_re.search(body, 0) else { return false };
    let quals = group(body, &declared, 1);
    for w in quals.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if *w == cs("volatile") || *w == cs("static") || *w == cs("extern") {
            return false;
        }
    }
    re(&format!(r"(?&)\s*\(?\s*{el}\b")).search(body, 0).is_none()
}

type RunItem = (Text, usize, usize);

fn runs_of(clean: &[char], opening: usize, end: usize) -> Vec<Vec<RunItem>> {
    let body = &clean[opening..end];
    let assign_re = re(&format!(r"(?<=[;{{}}])\s*\b({IDENT})\s*=\s*{LITERAL}\s*;"));
    let mut known: BTreeMap<Text, bool> = BTreeMap::new();
    let mut runs: Vec<Vec<RunItem>> = Vec::new();
    let mut run: Vec<RunItem> = Vec::new();
    for m in finditer(&assign_re, clean, opening, end) {
        let local = group(clean, &m, 1).to_vec();
        let is_plain = *known.entry(local.clone()).or_insert_with(|| plain_local(body, &local));
        let start = m[2].unwrap();
        let joined = !run.is_empty() && strip(&clean[run.last().unwrap().2..start]).is_empty();
        if !joined || !is_plain || run.iter().any(|item| item.0 == local) {
            runs.push(std::mem::take(&mut run));
        }
        if is_plain {
            run.push((local, start, m[1].unwrap()));
        }
    }
    runs.push(run);
    runs.into_iter().filter(|found| found.len() >= 2).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let runs = runs_of(&part.clean, part.opening, part.end);
    let mut result: Vec<(String, Text)> = Vec::new();
    let mut selective = Vec::new();
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut shapes: BTreeSet<Vec<Text>> = BTreeSet::new();
    let mut sorted_runs = runs.clone();
    sorted_runs.sort_by(|a, b| b.len().cmp(&a.len()));
    for reference in sorted_runs {
        let names: Vec<Text> = reference.iter().map(|item| item.0.clone()).collect();
        let name_set: BTreeSet<Text> = names.iter().cloned().collect();
        let peers: Vec<&Vec<RunItem>> = runs
            .iter()
            .filter(|run| {
                if 3 * run.len() < 2 * names.len() {
                    return false;
                }
                let run_names: Vec<Text> = run.iter().map(|item| item.0.clone()).collect();
                let run_set: BTreeSet<Text> = run_names.iter().cloned().collect();
                if !run_set.is_subset(&name_set) {
                    return false;
                }
                let expected: Vec<Text> = names.iter().filter(|n| run_set.contains(*n)).cloned().collect();
                run_names == expected
            })
            .collect();
        if peers.len() < 2 || shapes.contains(&names) {
            continue;
        }
        shapes.insert(names.clone());
        let same_initializers = peers.iter().all(|run| {
            run.len() == reference.len() && run.iter().zip(&reference).all(|(site, base)| {
                strip(&part.clean[site.1..site.2]) == strip(&part.clean[base.1..base.2])
            })
        });
        for size in 1..names.len() {
            for first in 0..=(names.len() - size) {
                let group_set: BTreeSet<Text> = names[first..first + size].iter().cloned().collect();
                for last in [true, false] {
                    let mut edits: Vec<(usize, usize, Text)> = Vec::new();
                    for run in &peers {
                        let held: Vec<&RunItem> = run.iter().filter(|item| group_set.contains(&item.0)).collect();
                        if 2 * held.len() <= size || held.len() == run.len() {
                            continue;
                        }
                        let others: Vec<&RunItem> = run.iter().filter(|item| !group_set.contains(&item.0)).collect();
                        let order: Vec<&RunItem> = if last {
                            others.into_iter().chain(held).collect()
                        } else {
                            held.into_iter().chain(others).collect()
                        };
                        for (old, new) in run.iter().zip(order.iter()) {
                            if old != *new {
                                edits.push((old.1, old.2, source[new.1..new.2].to_vec()));
                            }
                        }
                    }
                    let touched: Vec<_> = peers.iter().filter_map(|run| {
                        let span = run[0].1..run.last().unwrap().2;
                        edits.iter().any(|e| span.contains(&e.0)).then_some(span)
                    }).collect();
                    if touched.len() < 2 {
                        continue;
                    }
                    let text = edit(source, &edits);
                    if seen.contains(&text) {
                        continue;
                    }
                    seen.push(text.clone());
                    result.push((FAMILY.to_string(), text));
                    if result.len() >= LIMIT {
                        return result;
                    }
                    // A few sibling arms can prefer the original schedule.
                    // Also offer short contiguous omissions from this edit.
                    if same_initializers && touched.len() >= 5 && selective.len() < 12 {
                        for omitted in touched.windows(2) {
                            let subset: Vec<_> = edits.iter().filter(|e| {
                                !omitted.iter().any(|arm| arm.contains(&e.0))
                            }).cloned().collect();
                            let child = edit(source, &subset);
                            if !seen.contains(&child) && !selective.contains(&child) {
                                selective.push(child);
                            }
                            if selective.len() >= 12 {
                                break;
                            }
                        }
                    }
                }
            }
        }
    }
    result.extend(selective.into_iter()
        .filter(|child| !seen.contains(child))
        .take(LIMIT - result.len())
        .map(|child| (FAMILY.to_string(), child)));
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_constant_run_shift.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&cs(f)), s(t)])
        })),
        _ => None,
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_two_neighboring_runs_in_the_original_order() {
        let run = "opacity = 176;\nsecondary = 176;";
        let swapped = "secondary = 176;\nopacity = 176;";
        let mut code = "void draw(int mode) {\nu8 opacity;\nu8 secondary;\n".to_owned();
        for arm in 0..5 {
            code.push_str(&format!("if (mode == {arm}) {{\n{run}\npublish();\n}}\n"));
        }
        code.push_str("}\n");
        let expected = code.replacen(run, swapped, 1)
            .replace(&format!("mode == 3) {{\n{run}"), &format!("mode == 3) {{\n{swapped}"))
            .replace(&format!("mode == 4) {{\n{run}"), &format!("mode == 4) {{\n{swapped}"));
        let candidates = variants(&cs(&code), &cs("draw"));
        assert!(candidates.iter().any(|(_, child)| *child == cs(&expected)));
        assert!(candidates.iter().any(|(_, child)| *child == cs(&code.replace(run, swapped))));
    }
}
