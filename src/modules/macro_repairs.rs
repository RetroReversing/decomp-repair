//! macro_repairs.py: bounded repairs outside opaque macro regions; never expand or rewrite directives.
//!
//! `variants` takes the Python's `generate` callable as a closure (`generate(masked) -> [(family, candidate)]`); the
//! differential test (tests/modgen/macro_repairs.py) gives both sides the same deterministic generator, built from a
//! list of `[family, old, new]` replace-first rules.
use super::csource::{blank, rfind_char};
use super::difflib::Matcher;
use super::{cs, rx};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

const IDENT: &str = r"[A-Za-z_]\w*";

pub type Protected = Vec<(usize, usize)>;

fn contains(t: &[char], p: &str) -> bool {
    let p = cs(p);
    t.windows(p.len()).any(|w| w == &p[..])
}

fn find_char(t: &[char], ch: char, from: usize) -> Option<usize> {
    (from..t.len()).find(|&i| t[i] == ch)
}

const COVERAGE: &str = "Macro repair coverage: conditional, multiline, included or token-pasting directives require preprocessing evidence; deterministic macro-region repairs skipped.";
const PROTECTED: &str = "Macro repair coverage: directives and macro-dependent statements are protected; only unaffected regions are eligible.";

/// `prepare(source, header='')`: `(masked or None, protected spans, coverage message)`.
pub fn prepare(source: &[char], header: &[char]) -> (Option<Vec<char>>, Protected, String) {
    let clean = blank(source);
    let line_re = rx(&[&cs(r"(?m)^[ \t]*#[^\n]*(?:\n|$)")], 0);
    let lines: Vec<(usize, usize)> = line_re.find_all(&clean).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
    let define = rx(&[&cs(&format!(r"(?:[ \t]*#[ \t]*define[ \t]+({IDENT})(?:\([^\n)]*\))?[^\n]*\n?)\Z"))], 0);
    let banned = rx(&[&cs(r"\b(?:volatile|restrict|asm|__asm__)\b")], 0);
    let ident = rx(&[&cs(IDENT)], 0);
    let mut definitions: Vec<(Vec<char>, BTreeSet<Vec<char>>)> = vec![]; // insertion-ordered dict
    for text in [header, source] {
        let b = blank(text);
        for m in line_re.find_all(&b) {
            let line = &b[m[0].unwrap()..m[1].unwrap()];
            let hit = define.match_at(line, 0);
            let ok = hit.as_ref().is_some_and(|_| {
                let ls: Vec<char> = line.iter().copied().skip_while(|c| py_isspace(*c)).collect();
                !line.contains(&'\\') && !ls.iter().skip(1).any(|c| *c == '#') && banned.search(line, 0).is_none()
            });
            if !ok {
                return (None, vec![], COVERAGE.to_string());
            }
            let h = hit.unwrap();
            let name = line[h[2].unwrap()..h[3].unwrap()].to_vec();
            let mut set: BTreeSet<Vec<char>> = ident.find_all(line).iter().map(|m| line[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
            set.remove(&name);
            set.remove(&cs("define"));
            if let Some(e) = definitions.iter_mut().find(|(k, _)| *k == name) { e.1 = set; } else { definitions.push((name, set)); }
        }
    }
    let mut names: BTreeSet<Vec<char>> = definitions.iter().map(|(k, _)| k.clone()).collect();
    loop {
        let mut expanded = names.clone();
        if !names.is_empty() {
            for n in &names {
                if let Some((_, d)) = definitions.iter().find(|(k, _)| k == n) {
                    expanded.extend(d.iter().cloned());
                }
            }
        }
        let changed = expanded != names;
        names = expanded;
        if !changed { break; }
    }
    let mut protected: Protected = lines.clone();
    for hit in ident.find_all(&clean) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if !names.contains(&clean[hs..he]) { continue; }
        let start = ";{}\n".chars().map(|c| rfind_char(&clean, c, hs)).max().unwrap() + 1;
        let stops: Vec<usize> = ";{}\n".chars().filter_map(|c| find_char(&clean, c, he)).collect();
        let end = match stops.iter().min() { Some(p) => p + 1, None => clean.len() };
        protected.push((start as usize, end));
    }
    let mut masked = source.to_vec();
    for &(s, e) in lines.iter().rev() {
        let repl: Vec<char> = source[s..e].iter().map(|c| if *c == '\n' { '\n' } else { ' ' }).collect();
        masked.splice(s..e, repl);
    }
    (Some(masked), protected, PROTECTED.to_string())
}

/// `variants(source, name, generate, header='')`: at most 24 candidates, edits kept clear of protected spans.
pub fn variants(source: &[char], generate: &dyn Fn(&[char]) -> Vec<(String, Vec<char>)>, header: &[char]) -> Vec<(String, Vec<char>)> {
    let (masked, protected, _) = prepare(source, header);
    let Some(masked) = masked else { return vec![] };
    let mut out: Vec<(String, Vec<char>)> = vec![];
    for (family, candidate) in generate(&masked) {
        if contains(&blank(&candidate), "#") { continue; }
        let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
        let mut broke = false;
        for (tag, a, b, c, d) in Matcher::new(&masked, &candidate).opcodes() {
            if tag == "equal" { continue; }
            if protected.iter().any(|&(s, e)| (a < e && b > s) || (a == b && s <= a && a <= e)) {
                broke = true;
                break;
            }
            edits.push((a, b, candidate[c..d].to_vec()));
        }
        if !broke {
            if !edits.is_empty() {
                let lo = edits.iter().map(|e| e.0).min().unwrap();
                let hi = edits.iter().map(|e| e.1).max().unwrap();
                if protected.iter().any(|&(s, e)| lo < e && hi > s) { continue; }
            }
            let mut text = source.to_vec();
            for (a, b, v) in edits.iter().rev() {
                text.splice(*a..*b, v.iter().copied());
            }
            if !edits.is_empty() && !out.iter().any(|(f, t)| *f == family && *t == text) {
                out.push((family, text));
            }
        }
        if out.len() >= 24 { break; }
    }
    out
}

/// `diagnostic(source)`: the coverage message when the source has directives, else `''`.
pub fn diagnostic(source: &[char]) -> String {
    if rx(&[&cs(r"(?m)^[ \t]*#")], 0).search(&blank(source), 0).is_some() { prepare(source, &[]).2 } else { String::new() }
}

/// Test generator shared with the Python stand-in: each rule `[family, old, new]` yields `(family, text.replace(old, new, 1))`.
pub fn rules_generate(rules: &[(String, Vec<char>, Vec<char>)], text: &[char]) -> Vec<(String, Vec<char>)> {
    rules.iter().map(|(f, old, new)| {
        let at = if old.is_empty() { Some(0) } else { (0..=text.len().saturating_sub(old.len())).find(|&i| i + old.len() <= text.len() && text[i..i + old.len()] == old[..]) };
        let t = match at {
            Some(i) => { let mut t = text[..i].to_vec(); t.extend_from_slice(new); t.extend_from_slice(&text[i + old.len()..]); t }
            None => text.to_vec(),
        };
        (f.clone(), t)
    }).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "macro_repairs.prepare" => {
            let (m, p, msg) = prepare(&text(a[0]), &text(a[1]));
            Some(tuple(&[opt(m, |v| s(&v)), list(&p, |(x, y)| tuple(&[x.to_string(), y.to_string()])), s(&cs(&msg))]))
        }
        "macro_repairs.variants" => {
            let rules: Vec<(String, Vec<char>, Vec<char>)> = items(a[2]).iter().map(|r| {
                let p = items(r);
                (text(p[0]).iter().collect(), text(p[1]), text(p[2]))
            }).collect();
            let gen = |t: &[char]| rules_generate(&rules, t);
            Some(list(&variants(&text(a[0]), &gen, &text(a[3])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "macro_repairs.diagnostic" => Some(s(&cs(&diagnostic(&text(a[0]))))),
        _ => None,
    }
}
