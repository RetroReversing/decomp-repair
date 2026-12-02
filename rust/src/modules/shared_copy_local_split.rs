//! shared_copy_local_split.py: a local copied from a different call result in each arm; the arms read the call result
//! directly (`shared_copy_local_direct`). Complete.
use super::declaration_scope_sink_repairs::{blocks, innermost};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "shared_copy_local_direct";
const LIMIT: usize = 4;

fn once_by_call(body: &[char], local: &[char]) -> bool {
    let e = esc(local);
    let assigns = re(&format!(r"(?<![\w.>]){e}\s*=(?!=)")).find_all(body).len();
    let calls = re(&format!(r"(?<![\w.>]){e}\s*=\s*{IDENT}\s*\(")).find_all(body).len();
    assigns == 1 && calls == 1
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end);
    let body = slice(clean, start, end);
    let all_blocks: Vec<(usize, usize)> = blocks(clean, part.opening, end).into_iter().filter(|b| b.0 > part.opening).collect();
    // (local, [(start, end, source)]) in first-seen order
    let mut copies: Vec<(Text, Vec<(usize, usize, Text)>)> = vec![];
    let copy = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*({IDENT})\s*;"));
    for hit in finditer(&copy, clean, start, end) {
        let v = clean[hit[2].unwrap()..hit[3].unwrap()].to_vec();
        let t = clean[hit[4].unwrap()..hit[5].unwrap()].to_vec();
        let item = (hit[0].unwrap(), hit[1].unwrap(), t);
        match copies.iter_mut().find(|(k, _)| *k == v) {
            Some(e) => e.1.push(item),
            None => copies.push((v, vec![item])),
        }
    }
    let mut result = vec![];
    for (local, hits) in &copies {
        let sources: BTreeSet<&Text> = hits.iter().map(|h| &h.2).collect();
        if hits.len() < 2 || sources.contains(local) || !sources.iter().all(|t| once_by_call(body, t)) {
            continue;
        }
        let copy_starts: BTreeSet<usize> = hits.iter().map(|h| h.0).collect();
        let e = esc(local);
        let assigned = re(&format!(r"(?<![\w.>]){e}\s*=(?!=)")).find_all(body);
        if assigned.iter().any(|h| !copy_starts.contains(&(start + h[0].unwrap()))) {
            continue;
        }
        let holders: Vec<Option<(usize, usize)>> = hits.iter().map(|h| innermost(&all_blocks, &[h.0])).collect();
        if holders.iter().any(|h| h.is_none()) || holders.iter().collect::<BTreeSet<_>>().len() < 2 {
            continue;
        }
        let copy_spans: BTreeSet<(usize, usize)> = hits.iter().map(|h| (h.0, h.1)).collect();
        let declared: Vec<(usize, usize)> = re_m(&format!(r"^[ \t]*(?:{IDENT}[\s*]+)+{e}\s*;"))
            .find_all(body)
            .iter()
            .map(|d| (start + d[0].unwrap(), start + d[1].unwrap()))
            .collect();
        let mut edits: Vec<(usize, usize, Text)> = copy_spans.iter().map(|&(a, b)| (a, b, vec![])).collect();
        let mut ok = true;
        for u in re(&format!(r"(?<![\w.>]){e}\b")).find_all(body) {
            let position = start + u[0].unwrap();
            if copy_spans.iter().chain(declared.iter()).any(|&(a, b)| a <= position && position < b) {
                continue;
            }
            let owners = hits.iter().zip(&holders).filter_map(|(h, holder)| {
                let holder = holder.unwrap();
                (holder.0 < position && position < holder.1 && h.1 <= position).then(|| (h.1, h.2.clone()))
            });
            let Some(best) = owners.max() else {
                ok = false;
                break;
            };
            edits.push((position, position + local.len(), best.1));
        }
        if ok && edits.len() > copy_spans.len() {
            result.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_copy_local_split.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&super::cs(f)), s(t)])))
        }
        _ => None,
    }
}

fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}
