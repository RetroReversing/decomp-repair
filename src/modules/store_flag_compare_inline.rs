//! store_flag_compare_inline.py: m2c's float compare flags (`v = 1; if (!(x <= K)) { v = 0; }`) written back as the compares.
//! `_drop_unused` walks a Python `set` of flag names (hash order, so Python itself varies between runs); the twin walks them
//! in order of first appearance, which only differs when two flags' declarations interact through the stale function span.
//! Beyond the Python: a flag cleared by a bare equality test (`v = 1; if (x != K) { v = 0; }`, m2c's spelling of `x == K`)
//! is a web too, so the child of every web has all of a function's flags.
use super::csource::{blank, find, sub};
use super::wave3_i_util::*;
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};
use std::collections::HashSet;

const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";
const KEYWORDS: &str = r"\b(?:if|else|while|for|do|switch|case|default|goto|return|break|continue)\b";

fn span_of(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let pat = rx(&[&cs(r"\b"), &escape(name), &cs(r"\s*\([^{};]*\)\s*{")], 0);
    let m = pat.search(sl(&clean, sp.0, sp.1), 0)?;
    Some((sp.0 + m[1].unwrap() - 1, sp.1))
}

fn mention(var: &[char]) -> Regex { rx(&[&cs(r"(?<![\w.>])"), &escape(var), &cs(r"\b")], 0) }

fn written(name: &[char], text: &[char]) -> bool {
    let e = escape(name);
    rx(&[&cs(r"(?<![\w.>])"), &e, &cs(r"\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")], 0).search(text, 0).is_some()
        || rx(&[&cs(r"(?:\+\+|--)\s*"), &e, &cs(r"\b|\b"), &e, &cs(r"\s*(?:\+\+|--)|&\s*"), &e, &cs(r"\b")], 0).search(text, 0).is_some()
}

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT, 0).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn plain(cmp: &[char]) -> bool {
    re(&format!(r"\b{IDENT}\s*\(|\+\+|--|[^=!<>]=(?!=)|\?|,"), 0).search(cmp, 0).is_none()
}

fn memory(cmp: &[char]) -> bool {
    re(r"->|\*|\[|[A-Za-z_)\]]\s*\.", 0).search(cmp, 0).is_some()
}

fn stores(text: &[char], body: &[char]) -> bool {
    let assign = re(r"([^;{}()]*?)\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)", 0);
    let ident = re(&format!(r"(?:{IDENT})\Z"), 0);
    for m in assign.find_all(text) {
        let lhs = strip(g(text, &m, 1));
        if lhs.is_empty() || "=!<>".contains(*lhs.last().unwrap()) { continue; }
        if ident.match_at(lhs, 0).is_none() || rx(&[&cs(r"^[ \t]*[A-Za-z_][\w ]*?[ \t*]+"), &escape(lhs), &cs(r"[ \t]*;")], MULTILINE).search(body, 0).is_none() {
            return true;
        }
    }
    false
}

/// `_condition(text, at)`: the parenthesised condition of the first `if` at or after `at` (a negative `at` reads from 0).
fn condition(text: &[char], at: isize) -> Option<(usize, usize)> {
    let m = re(r"\bif\s*\(", 0).search(text, at.max(0) as usize)?;
    let mut depth = 0;
    for j in m[1].unwrap() - 1..text.len() {
        if text[j] == '(' { depth += 1; } else if text[j] == ')' {
            depth -= 1;
            if depth == 0 { return Some((m[1].unwrap() - 1, j + 1)); }
        }
    }
    None
}

struct Web { start: usize, end: usize, c0: usize, c1: usize, var: Text, cmp: Text, m0: usize, m1: usize }

fn webs(source: &[char], name: &[char]) -> Vec<Web> {
    let Some(span) = span_of(source, name) else { return vec![] };
    let clean = blank(source);
    let def = re(&format!(r"^([ \t]*)({IDENT})\s*=\s*1\s*;[ \t]*\n((?:[ \t]*[^;{{}}\n]*;[ \t]*\n){{0,3}}?)([ \t]*)if\s*\(\s*(?:!\s*\(([^;{{}}]*?(?:<=|>=|<|>|==|!=)[^;{{}}]*?)\)|([^;{{}}()=!<>&|?]+?)(==|!=)([^;{{}}()=!<>&|?]+?))\s*\)\s*(?:{{\s*(?P=2)\s*=\s*0\s*;\s*}}|(?P=2)\s*=\s*0\s*;)[ \t]*\n").replace("(?P=2)", r"\2"), MULTILINE);
    let kw = re(KEYWORDS, 0);
    let head = &clean[..span.1.min(clean.len())];
    let mut out = vec![];
    for hit in finditer(&def, &clean, span.0, span.1) {
        let var = g(&clean, &hit, 2).to_vec();
        // `if (a != b) { v = 0; }` has no `!( )` around it: the flag is the opposite test. Only `==` and `!=` are
        // read that way, since they alone are each other's opposite for floats too (`!(a < b)` is not `a >= b`).
        let cmp = if hit[10].is_some() {
            strip(g(&clean, &hit, 5)).to_vec()
        } else {
            let opposite = if g(&clean, &hit, 7) == &cs("==")[..] { "!=" } else { "==" };
            cat(&[strip(g(&clean, &hit, 6)), &cs(" "), &cs(opposite), &cs(" "), strip(g(&clean, &hit, 8))])
        };
        let mid = g(&clean, &hit, 3);
        let mention_rx = mention(&var);
        if !plain(&cmp) || mention_rx.search(mid, 0).is_some() || idents(&cmp).iter().any(|n| written(n, mid)) { continue; }
        if kw.search(mid, 0).is_some() { continue; }
        let Some(usage) = mention_rx.search(head, hit[1].unwrap()) else { continue };
        let us = usage[0].unwrap();
        let Some(cond) = condition(&clean, rfind_ch(&clean, '\n', 0, us)) else { continue };
        if !(cond.0 < us && us < cond.1) || cond.0 < hit[1].unwrap() { continue; }
        if mention_rx.find_all(&clean[..cond.1]).iter().filter(|m| m[0].unwrap() >= cond.0).count() != 1 { continue; }
        let between = sl(&clean, hit[1].unwrap(), cond.0);
        if mention_rx.search(between, 0).is_some() { continue; }
        if idents(&cmp).iter().any(|n| written(n, between)) { continue; }
        if memory(&cmp) && stores(between, sl(&clean, span.0, span.1)) { continue; }
        if let Some(after) = mention_rx.search(head, cond.1) {
            let again = rx(&[&escape(&var), &cs(r"\s*=\s*1\s*;")], 0);
            if again.match_at(from(&clean, after[0].unwrap()), 0).is_none() { continue; }
        }
        out.push(Web { start: hit[0].unwrap(), end: hit[1].unwrap(), c0: cond.0, c1: cond.1, var, cmp, m0: span_of_group(&hit, 3).0, m1: span_of_group(&hit, 3).1 });
    }
    out
}

fn span_of_group(c: &[Option<usize>], n: usize) -> (usize, usize) { (c[2 * n].unwrap(), c[2 * n + 1].unwrap()) }

fn balanced(t: &[char]) -> bool {
    let mut depth = 0i64;
    for &c in t {
        depth += (c == '(') as i64;
        depth -= (c == ')') as i64;
        if depth < 0 { return false; }
    }
    depth == 0
}

fn definition_order(text: &[char], names: &[Text]) -> Text {
    if names.len() != 2 { return text.to_vec(); }
    let (first, second) = (&names[0], &names[1]);
    let shapes: [(&str, &str, &str, &str); 2] = [
        (r"(\(\s*\(\s*\(\s*)", r"(\s*\^\s*1\s*\)\s*\|\s*\(\s*)", r"(\s*\^\s*1\s*\)\s*\)\s*!=\s*0\s*\))", ""),
        (r"(\(\s*\(?\s*)", r"(\s*&\s*)", r"(\s*\)?)", ""),
    ];
    for (p1, p2, p3, _) in shapes {
        let pattern = rx(&[&cs(p1), &escape(second), &cs(p2), &escape(first), &cs(p3), &cs(r"(?=\s*(?:&&|\|\||\)|$))")], 0);
        if let Some(m) = pattern.match_at(text, 0) {
            return cat(&[&text[..m[0].unwrap()], g(text, &m, 1), first, g(text, &m, 2), second, g(text, &m, 3), from(text, m[1].unwrap())]);
        }
    }
    text.to_vec()
}

fn rewrite(source: &[char], webs: &[&Web]) -> Text {
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut conds: Vec<((usize, usize), Vec<(Text, Text)>)> = vec![];
    for w in webs {
        edits.push((w.start, w.m0, vec![]));
        edits.push((w.m1, w.end, vec![]));
        match conds.iter().position(|(k, _)| *k == (w.c0, w.c1)) {
            Some(i) => conds[i].1.push((w.var.clone(), w.cmp.clone())),
            None => conds.push(((w.c0, w.c1), vec![(w.var.clone(), w.cmp.clone())])),
        }
    }
    for ((c0, c1), uses) in &conds {
        let vars: Vec<Text> = uses.iter().map(|u| u.0.clone()).collect();
        let mut text = definition_order(sl(source, *c0, *c1), &vars);
        for (var, cmp) in uses {
            let negated = rx(&[&cs(r"\(\s*"), &escape(var), &cs(r"\s*\^\s*1\s*\)")], 0);
            text = sub(&negated, &text, &cat(&[&cs("!("), cmp, &cs(")")]));
            text = sub(&mention(var), &text, &cat(&[&cs("("), cmp, &cs(")")]));
        }
        let whole = re(r"(?:\(\s*\((.*)\)\s*!=\s*0\s*\))\Z", DOTALL);
        if let Some(m) = whole.match_at(&text, 0) {
            let inner = g(&text, &m, 1);
            if balanced(inner) { text = cat(&[&cs("("), strip(inner), &cs(")")]); }
        }
        edits.push((*c0, *c1, text));
    }
    edits.sort();
    let mut source = source.to_vec();
    for (a, b, text) in edits.into_iter().rev() {
        source = cat(&[sl(&source, 0, a), &text, from(&source, b)]);
    }
    source
}

fn drop_unused(source: &[char], name: &[char], names: &[Text]) -> Text {
    let Some(span) = span_of(source, name) else { return source.to_vec() };
    let mut source = source.to_vec();
    for var in names {
        let clean = blank(&source);
        if mention(var).find_all(&clean[..span.1.min(clean.len())]).iter().filter(|m| m[0].unwrap() >= span.0).count() == 1 {
            let decl = rx(&[&cs(r"^[ \t]*(?:[su](?:8|16|32)|int|char|short|unsigned int)[ \t]+"), &escape(var), &cs(r"[ \t]*;[ \t]*\n")], MULTILINE);
            if let Some(m) = decl.search(&source, 0) {
                source = cat(&[sl(&source, 0, m[0].unwrap()), from(&source, m[1].unwrap())]);
            }
        }
    }
    source
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let all = webs(source, name);
    if all.is_empty() { return vec![]; }
    let mut groups: Vec<((usize, usize), Vec<&Web>)> = vec![];
    for w in &all {
        match groups.iter().position(|(k, _)| *k == (w.c0, w.c1)) { Some(i) => groups[i].1.push(w), None => groups.push(((w.c0, w.c1), vec![w])) }
    }
    let uniq = |ws: &[&Web]| -> Vec<Text> {
        let mut seen: Vec<Text> = vec![];
        for w in ws { if !seen.contains(&w.var) { seen.push(w.var.clone()); } }
        seen
    };
    let every: Vec<&Web> = all.iter().collect();
    let mut out: Vec<Text> = vec![drop_unused(&rewrite(source, &every), name, &uniq(&every))];
    if groups.len() > 1 {
        for (_, group) in &groups { out.push(drop_unused(&rewrite(source, group), name, &uniq(group))); }
    }
    let mut seen: HashSet<Text> = HashSet::new();
    let mut unique = vec![];
    for child in out {
        if child != source && seen.insert(child.clone()) { unique.push((cs("store_flag_compare_inline"), child)); }
    }
    unique.truncate(LIMIT);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_flag_compare_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BARE: &str = "void f(f32 a, f32 b, s32 *o) {\n    s32 v0;\n    s32 v1;\n\n    v0 = 1;\n    if (a != 0.0f) {\n        v0 = 0;\n    }\n    v1 = 1;\n    if (!(b < -50.0f)) {\n        v1 = 0;\n    }\n    if (v0 & v1) {\n        *o = 1;\n    }\n    v1 = 1;\n    if (b == 0.0f) {\n        v1 = 0;\n    }\n    if ((*o != 2) & v1) {\n        *o = 3;\n    }\n}\n";

    #[test]
    fn bare_equality_flags_join_the_child_of_every_web() {
        let out = variants(&cs(BARE), &cs("f"));
        assert!(!out.is_empty());
        let first: String = out[0].1.iter().collect();
        assert!(first.contains("if ((a == 0.0f) & (b < -50.0f)) {"), "{first}");
        assert!(first.contains("if ((*o != 2) & (b != 0.0f)) {"), "{first}");
        assert!(!first.contains("v0") && !first.contains("v1"), "{first}");
    }

    #[test]
    fn a_bare_ordering_test_is_left_alone() {
        let source = "void f(f32 a, s32 *o) {\n    s32 v0;\n\n    v0 = 1;\n    if (a < 0.0f) {\n        v0 = 0;\n    }\n    if (v0 & *o) {\n        *o = 1;\n    }\n}\n";
        assert!(variants(&cs(source), &cs("f")).is_empty());
    }
}
