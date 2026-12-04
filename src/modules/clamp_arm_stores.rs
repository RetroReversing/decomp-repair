//! clamp_arm_stores.py: a clamp m2c merged into one store, written as the two stores the game branched to.
//! `variants(source, name)`; `None` where Python's `int(text, 0)` raises (a decimal with a leading zero in `_number`).
use super::csource::strip;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, py_int, re, span, Edit};
use super::{cs, rx};
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "clamp_arm_stores";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";
const LIMIT: usize = 8;
const FLOAT: &str = r"\(?\s*-?\s*(?:\d+\.\d*|\.\d+|\d+)(?:[eE][-+]?\d+)?[fF]?\s*\)?";

fn comma() -> Regex {
    re(&format!(
        r"(?P<indent>[ \t]*)(?P<var>{IDENT})\s*=\s*(?P<low>-\s*{NUMBER}[uU]?)\s*;[ \t]*\n[ \t]*if\s*\(\s*\(?(?P<lowtest>[^;{{}}]*?)\)?\s*\|\|\s*\(\s*(?P=var)\s*=\s*(?P<high>{NUMBER}[uU]?)\s*,\s*\(\s*\(\s*(?P<hightest>[^;{{}}]*?)\s*\)\s*==\s*0\s*\)\s*\)\s*\)\s*{{[ \t]*\n[ \t]*(?P<dst>[^;{{}}=]+?)\s*=\s*(?P=var)\s*;[ \t]*\n[ \t]*}}[ \t]*\n"
    ))
}

fn goto() -> Regex {
    re(&format!(
        r"(?P<indent>[ \t]*)(?P<var>{IDENT})\s*=\s*(?P<low>-\s*{NUMBER}[uU]?)\s*;[ \t]*\n[ \t]*if\s*\(\s*(?P<x>[^;{{}}]*?)\s*>=\s*-\s*(?P<k>{NUMBER})[uU]?\s*\)\s*{{[ \t]*\n[ \t]*if\s*\(\s*(?P=x)\s*>=\s*(?P<k1>{NUMBER})\s*\)\s*{{[ \t]*\n[ \t]*(?P=var)\s*=\s*(?P<high>{NUMBER}[uU]?)\s*;[ \t]*\n[ \t]*goto\s+(?P<label>{IDENT})\s*;[ \t]*\n[ \t]*}}[ \t]*\n[ \t]*}}\s*else\s*{{[ \t]*\n(?:[ \t]*{{[^;{{}}]*;[ \t]*}}[ \t]*\n)?(?P<labelline>[ \t]*)(?P=label):[ \t]*\n?[ \t]*(?P<dst>[^;{{}}=]+?)\s*=\s*(?P=var)\s*;[ \t]*\n[ \t]*}}[ \t]*\n"
    ))
}

fn float_comma() -> Regex {
    re(&format!(
        r"(?P<indent>[ \t]*)(?P<var>{IDENT})\s*=\s*(?P<low>{FLOAT})\s*;[ \t]*\n[ \t]*if\s*\(\s*\((?P<lowtest>[^;{{}}|]*?)\)\s*\|\|\s*\(\s*\(\s*(?P=var)\s*=\s*(?P<high>{FLOAT})\s*,\s*(?P<hightest>[^;{{}}|,]*?)\s*\)\s*\)\s*\)\s*{{[ \t]*\n[ \t]*(?P<dst>[^;{{}}=]+?)\s*=\s*(?P=var)\s*;[ \t]*\n[ \t]*}}[ \t]*\n"
    ))
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn no_space(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| c != ' ').collect()
}

fn contains(hay: &[char], needle: &[char]) -> bool {
    needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle)
}

/// `_bare(number)`.
fn bare(number: &[char]) -> Text {
    let squashed: Text = number.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect();
    let trimmed = strip(number);
    if re(r"\(\s*-?[^()]*\)\Z").match_at(trimmed, 0).is_some() {
        let mut s = &squashed[..];
        while let Some(f) = s.first() { if *f == '(' || *f == ')' { s = &s[1..] } else { break } }
        while let Some(l) = s.last() { if *l == '(' || *l == ')' { s = &s[..s.len() - 1] } else { break } }
        s.to_vec()
    } else {
        trimmed.to_vec()
    }
}

/// `_number(text)`: `int(text, 0)` of digits (hex or decimal) after dropping spaces and a `u` suffix; `None` = ValueError.
fn number(text: &[char]) -> Option<i128> {
    let mut t = no_space(text);
    if matches!(t.last(), Some('u') | Some('U')) {
        t.pop();
    }
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(&t, 16);
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    py_int(&t, 10)
}

fn drop_suffix(t: &[char]) -> Text {
    let mut t = t.to_vec();
    if matches!(t.last(), Some('u') | Some('U')) {
        t.pop();
    }
    t
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let mut edits: Vec<Edit> = vec![];
    let mut seen: BTreeSet<usize> = BTreeSet::new();
    let (c, f, g) = (comma(), float_comma(), goto());
    let n = |r: &Regex, k: &str| r.names[k];
    let text = |s: String| cs(&s);
    for hit in finditer(&c, clean, part.opening, part.end) {
        let low = no_space(group(clean, &hit, n(&c, "low")));
        let high = group(clean, &hit, n(&c, "high"));
        let indent = st(group(clean, &hit, n(&c, "indent")));
        let lowtest = strip(group(clean, &hit, n(&c, "lowtest")));
        let hightest = strip(group(clean, &hit, n(&c, "hightest")));
        let var = group(clean, &hit, n(&c, "var"));
        let both: Text = [lowtest, hightest].concat();
        if lowtest.is_empty() || hightest.is_empty() || contains(&both, var) || low[0] != '-' {
            continue;
        }
        let dst = st(strip(group(clean, &hit, n(&c, "dst"))));
        let t = text(format!(
            "{indent}if ({}) {{\n{indent}    {dst} = {};\n{indent}}} else if (!({})) {{\n{indent}    {dst} = {};\n{indent}}}\n",
            st(lowtest), st(&low), st(hightest), st(high)
        ));
        let (s, e) = span(&hit, 0);
        edits.push((s, e, t));
        seen.insert(s);
    }
    for hit in finditer(&f, clean, part.opening, part.end) {
        let (s, e) = span(&hit, 0);
        if seen.contains(&s) {
            continue;
        }
        let lowtest = strip(group(clean, &hit, n(&f, "lowtest")));
        let hightest = strip(group(clean, &hit, n(&f, "hightest")));
        let var = group(clean, &hit, n(&f, "var"));
        let (low, high) = (bare(group(clean, &hit, n(&f, "low"))), bare(group(clean, &hit, n(&f, "high"))));
        let both: Text = [lowtest, hightest].concat();
        let lh: Text = [&low[..], &high[..]].concat();
        if lowtest.is_empty() || hightest.is_empty() || contains(&both, var) || !lh.contains(&'.') {
            continue;
        }
        let indent = st(group(clean, &hit, n(&f, "indent")));
        let dst = st(strip(group(clean, &hit, n(&f, "dst"))));
        let t = text(format!(
            "{indent}if ({}) {{\n{indent}    {dst} = {};\n{indent}}} else if ({}) {{\n{indent}    {dst} = {};\n{indent}}}\n",
            st(lowtest), st(&low), st(hightest), st(&high)
        ));
        edits.push((s, e, t));
        seen.insert(s);
    }
    for hit in finditer(&g, clean, part.opening, part.end) {
        let (s, e) = span(&hit, 0);
        if seen.contains(&s) {
            continue;
        }
        let (k1t, kt) = (group(clean, &hit, n(&g, "k1")), group(clean, &hit, n(&g, "k")));
        // Python evaluates `_number(k1) != _number(k) + 1`: either raising keeps the Python.
        let k1v = number(k1t)?;
        let kv = number(kt)?;
        if k1v != kv + 1 {
            continue;
        }
        let indent = st(group(clean, &hit, n(&g, "indent")));
        let x = st(strip(group(clean, &hit, n(&g, "x"))));
        let dst = st(strip(group(clean, &hit, n(&g, "dst"))));
        let lowraw: Text = no_space(group(clean, &hit, n(&g, "low")));
        let stripped: Text = lowraw.iter().copied().skip_while(|&c| c == '-').collect();
        let low = format!("-{}", st(&drop_suffix(&stripped)));
        let t = text(format!(
            "{indent}if ({x} < {low}) {{\n{indent}    {dst} = {low};\n{indent}}} else if ({x} >= {}) {{\n{indent}    {dst} = {};\n{indent}}}\n",
            st(k1t), st(&drop_suffix(group(clean, &hit, n(&g, "high"))))
        ));
        edits.push((s, e, t));
    }
    let mut result: Vec<(Text, Text)> = vec![];
    for e in edits.iter().take(LIMIT) {
        result.push((cs(FAMILY), edit(source, &[e.clone()])));
    }
    if edits.len() > 1 {
        result.push((cs(FAMILY), edit(source, &edits)));
    }
    let _ = rx;
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "clamp_arm_stores.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
