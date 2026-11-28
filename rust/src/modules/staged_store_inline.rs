//! staged_store_inline.py: a run of values computed into locals and stored right after, written as the direct stores.
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re_m, slice, span};

type Text = Vec<char>;

const FAMILY: &str = "staged_store_inline";

/// `variants(source, name)`: proposals, each run of staged values and their stores, written as direct stores.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let assign = re_m(&format!(r"^([ \t]*)({IDENT})[ \t]*=(?!=)[ \t]*([^;{{}}\n]+);[ \t]*\n"));
    let store = re_m(&format!(r"^[ \t]*([^;{{}}\n=]+?)[ \t]*=(?!=)[ \t]*({IDENT})[ \t]*;[ \t]*\n"));
    let body = slice(clean, part.opening, part.end).to_vec();
    let mut runs: Vec<Vec<Vec<Option<usize>>>> = vec![];
    for hit in finditer(&assign, clean, part.opening + 1, part.end) {
        match runs.last_mut() {
            Some(r) if r.last().unwrap()[1] == hit[0] => r.push(hit),
            _ => runs.push(vec![hit]),
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for whole in &runs {
        for first in 0..whole.len() {
            let run = &whole[first..];
            let names: Vec<Text> = run.iter().map(|h| group(clean, h, 2).to_vec()).collect();
            let mut uniq = names.clone();
            uniq.sort();
            uniq.dedup();
            if uniq.len() != names.len() {
                continue;
            }
            let mut stores = vec![];
            let mut at = run.last().unwrap()[1].unwrap();
            for number in 0..run.len() {
                let Some(hit) = store.match_at(clean, at) else { break };
                if group(clean, &hit, 2) != &names[number][..] {
                    break;
                }
                at = hit[1].unwrap();
                stores.push(hit);
            }
            if stores.len() != run.len() {
                continue;
            }
            let counts: Vec<usize> = names
                .iter()
                .map(|n| re_m(&format!(r"(?<![\w.>]){}\b", n.iter().collect::<String>())).find_all(&body).len())
                .collect();
            let declared: Vec<Option<Vec<Option<usize>>>> = names
                .iter()
                .map(|n| re_m(&format!(r"^[ \t]*[\w ]+?[ \t]+{}[ \t]*;[ \t]*\n", n.iter().collect::<String>())).search(&body, 0))
                .collect();
            if counts.iter().any(|&c| c != 3) || !declared.iter().all(|d| d.is_some()) {
                continue;
            }
            let mut text: Text = vec![];
            for i in 0..run.len() {
                text.extend_from_slice(group(clean, &run[i], 1));
                text.extend_from_slice(strip(group(clean, &stores[i], 1)));
                text.extend(" = ".chars());
                let (v0, v1) = span(&run[i], 3);
                text.extend_from_slice(strip(&source[v0..v1]));
                text.extend(";\n".chars());
            }
            let mut edits = vec![(run[0][0].unwrap(), at, text)];
            for d in declared.iter().flatten() {
                edits.push((part.opening + d[0].unwrap(), part.opening + d[1].unwrap(), vec![]));
            }
            let item = (FAMILY.to_string(), edit(source, &edits));
            out.push(item);
            break;
        }
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for item in out {
        if !uniq.contains(&item) {
            uniq.push(item);
        }
    }
    uniq.truncate(4);
    uniq
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "staged_store_inline.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
