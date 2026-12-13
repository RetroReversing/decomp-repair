//! decrement_use_hoist.py: an update that reads a counter after its decrement, written above the decrement as `(n - 1)`.
use super::csource::sub;
use super::integer_repair_support::{edit, view, IDENT};
use super::local_weight_ladder::{declaration, parameters};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::{BTreeSet, HashSet};

const FAMILY: &str = "decrement_use_hoist";
const LIMIT: usize = 8;

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn mention(name: &[char]) -> Regex {
    re(&format!(r"(?<![\w.>]){}\b", esc(name)))
}

fn assigns(text: &[char], name: &[char]) -> bool {
    let e = esc(name);
    re(&format!(
        r"(?<![\w.>]){e}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{e}\b|(?<![\w.>]){e}\s*(?:\+\+|--)|(?&)\s*{e}\b"
    ))
    .search(text, 0)
    .is_some()
}

/// `variants(source, name)`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, end) = (&part.clean, part.end);
    let mut names: HashSet<Text> = parameters(&part).into_iter().collect();
    for text in slice(clean, part.opening + 1, part.end).split(|&c| c == '\n') {
        if let Some(m) = declaration(text) {
            names.insert(group(text, &m, 4).to_vec());
        }
    }
    let mut result: Vec<(String, Text)> = vec![];
    let mut seen: HashSet<Text> = HashSet::new();
    let decrement = re_m(&format!(r"^([ \t]*)(?:({IDENT})\s*--|--\s*({IDENT})|({IDENT})\s*-=\s*1)\s*;[ \t]*\n"));
    let line_re = re_m(r"^([ \t]*)([^\n]*)\n");
    let update = re(&format!(r"({IDENT})\s*([-+*/%&|^]|<<|>>)?=(?!=)\s*([^;{{}}]+);\Z"));
    let ident = re(IDENT);
    let call = re(&format!(r"{IDENT}\s*\(|\+\+|--"));
    for dec in finditer(&decrement, clean, part.opening + 1, end) {
        let counter = [2, 3, 4].iter().find(|&&g| dec[2 * g].is_some()).map(|&g| group(clean, &dec, g).to_vec()).unwrap();
        if !names.contains(&counter) {
            continue;
        }
        let m = mention(&counter);
        let dec_end = dec[1].unwrap();
        let mut depth: isize = 0;
        let mut block_end = end;
        let mut at = dec_end;
        while at < end {
            depth += (clean[at] == '{') as isize - (clean[at] == '}') as isize;
            if depth < 0 {
                block_end = at;
                break;
            }
            at += 1;
        }
        let region = slice(clean, dec_end, block_end);
        for line in finditer(&line_re, region, 0, region.len()) {
            let s_text = group(region, &line, 2);
            let start = dec_end + line[4].unwrap();
            let stop = start + super::pattern_repairs::rstrip(s_text).len();
            let Some(u) = update.match_at(&clean[..stop.min(clean.len())], start) else { continue };
            let between = slice(clean, dec_end, start);
            if between.iter().filter(|&&c| c == '{').count() != between.iter().filter(|&&c| c == '}').count() {
                continue;
            }
            let x = group(clean, &u, 1);
            let (e_start, e_end) = (u[6].unwrap(), u[7].unwrap());
            let expr = &clean[e_start..e_end];
            if x == &counter[..] || !names.contains(x) || m.search(expr, 0).is_none() || call.search(expr, 0).is_some()
                || mention(x).search(between, 0).is_some() || assigns(between, &counter)
            {
                continue;
            }
            let idents: BTreeSet<Text> = ident.find_all(expr).iter().map(|c| expr[c[0].unwrap()..c[1].unwrap()].to_vec()).collect();
            if idents.iter().any(|i| i != &counter && assigns(between, i)) {
                continue;
            }
            let mut moved: Text = source[start..e_start].to_vec();
            let repl = cs(&format!("({} - 1)", counter.iter().collect::<String>()));
            moved.extend(sub(&m, &source[e_start..stop], &repl));
            let mut ins: Text = group(clean, &dec, 1).to_vec();
            ins.extend(moved);
            ins.push('\n');
            let edits = [(dec[0].unwrap(), dec[0].unwrap(), ins), (dec_end + line[0].unwrap(), dec_end + line[1].unwrap(), vec![])];
            let text = edit(source, &edits);
            if text != source && seen.insert(text.clone()) {
                result.push((FAMILY.into(), text));
            }
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "decrement_use_hoist.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        n if n.starts_with("decrement_use_hoist.") => Some("ni".into()),
        _ => None,
    }
}
