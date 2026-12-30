//! local_store_group_swap.py: two neighbouring groups of stores to two different locals written in the other order, as whole
//! groups. `variants(source, name)` is the only public function.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
const FAMILY: &str = "local_store_group_swap";
const LIMIT: usize = 12;
const KEYWORDS: [&str; 11] = ["return", "goto", "break", "continue", "case", "else", "do", "sizeof", "typedef", "extern", "static"];
const DECLARATION: &str = r"^[ \t]*((?:[A-Za-z_]\w*[ \t]+)+)(\**)[ \t]*([A-Za-z_]\w*)[ \t]*((?:\[[^\]\n]*\])*)[ \t]*;[ \t]*$";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_locals(body)`: `{name: is_array}` of the declared locals that are not pointers or declared twice.
fn locals(body: &[char]) -> BTreeMap<Text, bool> {
    let mut found: Vec<(Text, Option<bool>)> = vec![];
    for decl in finditer(&re_m(DECLARATION), body, 0, body.len()) {
        let words = st(group(body, &decl, 1));
        let first = words.split_whitespace().next().unwrap_or("");
        if KEYWORDS.contains(&first) || !group(body, &decl, 2).is_empty() {
            continue;
        }
        let name = group(body, &decl, 3).to_vec();
        match found.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = None,
            None => found.push((name, Some(!group(body, &decl, 4).is_empty()))),
        }
    }
    found.into_iter().filter_map(|(n, a)| a.map(|a| (n, a))).collect()
}

/// `_safe(body, name, array)`: the address is never taken, and an array is always indexed.
fn safe(body: &[char], name: &[char], array: bool) -> bool {
    let n = st(name);
    if re(&format!(r"(?&)\s*{n}\b")).search(body, 0).is_some() {
        return false;
    }
    if array {
        let decl = re_m(DECLARATION);
        for mention in re(&format!(r"(?<!\.)(?<!->)\b{n}\b")).find_all(body) {
            let (ms, me) = (mention[0].unwrap(), mention[1].unwrap());
            let after = slice(body, me, me + 40);
            if re(r"\s*\[").match_at(after, 0).is_some() {
                continue;
            }
            let line_start = body[..ms].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let line_end = body[me.min(body.len())..].iter().position(|&c| c == '\n').map_or(body.len(), |p| me + p);
            if decl.match_at(slice(body, line_start, line_end), 0).is_some() {
                continue;
            }
            return false;
        }
    }
    true
}

struct Item {
    start: usize,
    end: usize,
    indent: Text,
    base: Text,
    sub_value: Text,
}

/// `_store(line)`: the match of an assignment line, `None` for calls, `++`/`--` and anything else.
fn store(line: &[char]) -> Option<(Text, Text, Text, Text)> {
    let found = re(r"^([ \t]*)([A-Za-z_]\w*)((?:\[[^\]\n;]*\]|\.[A-Za-z_]\w*)*)[ \t]*=(?!=)[ \t]*([^;{}\n]+);[ \t]*$").match_at(line, 0)?;
    let text = st(line);
    if text.contains("++") || text.contains("--") {
        return None;
    }
    let call = re(r"\b(?!(?:sizeof)\b)[A-Za-z_]\w*\s*\(");
    if call.search(group(line, &found, 4), 0).is_some() || call.search(group(line, &found, 3), 0).is_some() {
        return None;
    }
    Some((group(line, &found, 1).to_vec(), group(line, &found, 2).to_vec(), group(line, &found, 3).to_vec(), group(line, &found, 4).to_vec()))
}

fn reads(items: &[&Item], name: &[char]) -> bool {
    let word = re(&format!(r"\b{}\b", st(name)));
    items.iter().any(|i| word.search(&i.sub_value, 0).is_some())
}

/// `variants(source, name)`: neighbouring store groups to two safe locals swapped (at most 12).
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let body = slice(clean, lo, hi);
    if re(r"\bvolatile\b").search(body, 0).is_some() {
        return vec![];
    }
    let local = locals(body);
    let safe_names: BTreeSet<Text> = local.iter().filter(|(n, &a)| safe(body, n, a)).map(|(n, _)| n.clone()).collect();
    let mut rows: Vec<(usize, usize, &[char])> = vec![];
    let mut at = lo;
    for text in body.split(|&c| c == '\n') {
        rows.push((at, at + text.len(), text));
        at += text.len() + 1;
    }
    let mut runs: Vec<Vec<Item>> = vec![];
    let mut run: Vec<Item> = vec![];
    for (start, end, text) in rows {
        let found = store(text);
        let make = |f: (Text, Text, Text, Text)| {
            let mut sv = f.2.clone();
            // kept apart: `.x` run into `scale * y` would hide the read of `scale`
            sv.push(' ');
            sv.extend_from_slice(&f.3);
            Item { start, end, indent: f.0, base: f.1, sub_value: sv }
        };
        match found {
            Some(f) => {
                if !run.is_empty() && f.0 == run.last().unwrap().indent {
                    run.push(make(f));
                    continue;
                }
                if run.len() >= 2 {
                    runs.push(std::mem::take(&mut run));
                }
                run = vec![make(f)];
            }
            None => {
                if run.len() >= 2 {
                    runs.push(std::mem::take(&mut run));
                }
                run = vec![];
            }
        }
    }
    if run.len() >= 2 {
        runs.push(run);
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for run in &runs {
        let mut groups: Vec<(Text, Vec<&Item>)> = vec![];
        for item in run {
            match groups.last_mut() {
                Some(g) if g.0 == item.base => g.1.push(item),
                _ => groups.push((item.base.clone(), vec![item])),
            }
        }
        for w in groups.windows(2) {
            let ((a, first), (b, second)) = (&w[0], &w[1]);
            if !safe_names.contains(a) || !safe_names.contains(b) || first.len().max(second.len()) < 2 {
                continue;
            }
            if reads(second, a) || reads(first, b) {
                continue;
            }
            let (start, end) = (first[0].start, second.last().unwrap().end);
            let mut lines: Vec<Text> = second.iter().map(|i| slice(source, i.start, i.end).to_vec()).collect();
            lines.extend(first.iter().map(|i| slice(source, i.start, i.end).to_vec()));
            let joined = lines.join(&'\n');
            let text = edit(source, &[(start, end, joined)] as &[Edit]);
            if text != source && out.iter().all(|(_, t)| *t != text) {
                out.push((cs(FAMILY), text));
            }
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "local_store_group_swap.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
