//! flag_temp_inline.py: a flag temporary m2c assigns in several places, written as the mask test where it is read
//! (`variants`). Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::integer_repair_support::{address_taken, edit, locals_for, view, View};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{re, re_m, rstrip, slice, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{finditer, strip};
use super::cs;
use std::collections::BTreeSet;

const LIMIT: usize = 8;
const FAMILY: &str = "flag_temp_inline";

fn assign_re() -> crate::pyre::Regex {
    re_m(r"^[ \t]*([A-Za-z_]\w*)[ \t]*=[ \t]*([A-Za-z_]\w*)[ \t]*&[ \t]*(0[xX][0-9a-fA-F]+|\d+)[ \t]*;[ \t]*\n")
}

/// `_writes(clean, name)`: how many plain, compound and increment writes of `name` the text holds.
fn writes(clean: &[char], name: &[char]) -> usize {
    let n = esc(name);
    re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"
    ))
    .find_all(clean)
    .len()
}

fn parameter_or_local(part: &View, name: &[char], word: &[char]) -> bool {
    let header = &part.clean[..part.opening];
    let signature = re(&format!(r"\b{}\s*\(([^()]*)\)\s*$", esc(name))).search(rstrip(header), 0);
    if locals_for(part).iter().any(|d| d.name(part) == word) {
        return true;
    }
    match signature {
        Some(sig) => {
            let h = rstrip(header);
            let params = strip(&h[sig[2].unwrap()..sig[3].unwrap()]);
            re(&format!(r"\b{}\s*(?:,|$)", esc(word))).search(params, 0).is_some()
        }
        None => false,
    }
}

/// `_holds_at_reads(source, name, part, word, hits, reads)`.
fn holds_at_reads(source: &[char], name: &[char], part: &View, word: &[char], hits: &[Vec<Option<usize>>], reads: &[usize]) -> Result<bool, Bail> {
    if !parameter_or_local(part, name, word) || address_taken(part.body(), word) || part.body().windows(8).any(|w| w == cs("volatile").as_slice()) {
        return Ok(false);
    }
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(false) };
    let n = flow.nodes.len();
    let mut sets: BTreeSet<usize> = BTreeSet::new();
    let mut kills: BTreeSet<usize> = BTreeSet::new();
    for (index, node) in flow.nodes.iter().enumerate() {
        if hits.iter().any(|h| node.start <= h[4].unwrap() && h[4].unwrap() < node.end) {
            sets.insert(index);
        } else if writes(&part.clean[node.start..node.end], word) > 0 {
            kills.insert(index);
        }
    }
    let mut before: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    for (index, node) in flow.nodes.iter().enumerate() {
        for &child in &node.successors {
            before[child].insert(index);
        }
    }
    let mut out: Vec<bool> = (0..n).map(|i| !kills.contains(&i)).collect();
    let entering = |out: &Vec<bool>, i: usize| Some(i) != flow.entry && before[i].iter().all(|&p| out[p]);
    let mut changed = true;
    while changed {
        changed = false;
        for i in 0..n {
            let value = sets.contains(&i) || (!kills.contains(&i) && entering(&out, i));
            if value != out[i] {
                out[i] = value;
                changed = true;
            }
        }
    }
    for &at in reads {
        let Some(index) = flow.nodes.iter().position(|nd| nd.start <= at && at < nd.end) else { return Ok(false) };
        if kills.contains(&index) || !entering(&out, index) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `_removal(clean, hit)`.
fn removal(clean: &[char], hit: &[Option<usize>]) -> Edit {
    let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
    let before = rstrip(&clean[..s]);
    let r = if matches!(before.last(), Some('{' | '}' | ';')) { vec![] } else { cs(";\n") };
    (s, e, r)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let mut seen: Vec<(Text, Vec<Vec<Option<usize>>>)> = vec![];
    for hit in finditer(&assign_re(), clean, part.opening, part.end) {
        let var = clean[hit[2].unwrap()..hit[3].unwrap()].to_vec();
        match seen.iter_mut().find(|(k, _)| *k == var) {
            Some(e) => e.1.push(hit),
            None => seen.push((var, vec![hit])),
        }
    }
    let mut by_var: Vec<Vec<Edit>> = vec![];
    for (var, hits) in &seen {
        let word_of = |h: &Vec<Option<usize>>| clean[h[4].unwrap()..h[5].unwrap()].to_vec();
        let mask_of = |h: &Vec<Option<usize>>| clean[h[6].unwrap()..h[7].unwrap()].to_vec();
        let pairs: BTreeSet<(Text, Text)> = hits.iter().map(|h| (word_of(h), mask_of(h))).collect();
        if pairs.len() != 1 || *var == word_of(&hits[0]) {
            continue;
        }
        let (word, mask) = (word_of(&hits[0]), mask_of(&hits[0]));
        if writes(body, var) != hits.len() {
            continue;
        }
        let assigned: Vec<(usize, usize)> = hits.iter().map(|h| (h[0].unwrap(), h[1].unwrap())).collect();
        let first_write = re(&format!(r"(?<![\w.>]){}\s*=(?!=)", esc(&word))).search(body, 0);
        let declaration = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t*]*[ \t*]{}[ \t]*;[ \t]*\n", esc(var))).search(body, 0);
        let reads: Vec<Vec<Option<usize>>> = re(&format!(r"(?<![\w.>]){}\b", esc(var)))
            .find_all(body)
            .into_iter()
            .filter(|m| {
                let s = m[0].unwrap();
                !assigned.iter().any(|&(a, b)| a <= part.opening + s && part.opening + s < b)
                    && !declaration.as_ref().map_or(false, |d| d[0].unwrap() <= s && s < d[1].unwrap())
            })
            .collect();
        if reads.is_empty() {
            continue;
        }
        let first_assigned = assigned.iter().map(|a| a.0).min().unwrap();
        let unchanging = writes(body, &word) <= 1
            && !reads.iter().any(|m| part.opening + m[0].unwrap() < first_assigned)
            && !first_write.as_ref().map_or(false, |fw| reads.iter().any(|m| m[0].unwrap() < fw[0].unwrap()));
        if !unchanging {
            let at: Vec<usize> = reads.iter().map(|m| part.opening + m[0].unwrap()).collect();
            if !holds_at_reads(source, name, &part, &word, hits, &at)? {
                continue;
            }
        }
        let mut edits: Vec<Edit> = hits.iter().map(|h| removal(clean, h)).collect();
        for m in &reads {
            let mut r: Text = cs("(");
            r.extend_from_slice(&word);
            r.extend(cs(" & "));
            r.extend_from_slice(&mask);
            r.push(')');
            edits.push((part.opening + m[0].unwrap(), part.opening + m[1].unwrap(), r));
        }
        if let Some(d) = &declaration {
            edits.push((part.opening + d[0].unwrap(), part.opening + d[1].unwrap(), vec![]));
        }
        by_var.push(edits);
    }
    let mut result: Vec<Text> = by_var.iter().take(LIMIT).map(|e| edit(source, e)).collect();
    if by_var.len() > 1 {
        let all: Vec<Edit> = by_var.iter().flatten().cloned().collect();
        result.push(edit(source, &all));
    }
    Ok(result.into_iter().filter(|t| t != source).map(|t| (FAMILY, t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "flag_temp_inline.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        }),
        _ => Some("ni".to_string()),
    }
}
