//! goto_loop_repairs.py: m2c's `goto` loop with a shared skip block, written as the `do`/`while` it came from.
use super::csource::{blank, find, splitlines, strip};
use super::pattern_repairs::{close, finditer, group, negate, re, slice};
use super::{cs, escape};
use crate::scan::py_isspace;

const FAMILY: &str = "goto_loop";

fn shape() -> crate::pyre::Regex {
    super::pattern_repairs::re_m(concat!(
        r"^[ \t]*(?P<loop>[A-Za-z_]\w*):[ \t]*\n",
        r"(?P<indent>[ \t]*)if \((?P<first>.*)\) \{[ \t]*\n(?P<step1>(?:[^\n:{}]*;[ \t]*\n)*?)[ \t]*goto (?P<label>\w+);[ \t]*\n",
        r"[ \t]*\}[ \t]*\n",
        r"[ \t]*if \((?P<second>.*)\) \{[ \t]*\n(?P<step2>(?:[^\n:{}]*;[ \t]*\n)*?)(?P=label):[ \t]*\n",
        r"(?P<body>(?:[^\n:{}]*;[ \t]*\n)*?)",
        r"[ \t]*if \((?P<exit>.*)\) \{[ \t]*\n[ \t]*return (?P<left>[^;\n]+);[ \t]*\n[ \t]*\}[ \t]*\n",
        r"[ \t]*goto (?P=loop);[ \t]*\n",
        r"[ \t]*\}[ \t]*\n",
        r"[ \t]*return (?P<found>[^;\n]+);[ \t]*\n"
    ))
}

/// `' '.join(text.split())`.
fn squash(t: &[char]) -> Vec<char> {
    let mut out = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `_not(condition)`.
fn not(condition: &[char]) -> Vec<char> {
    let c = strip(condition);
    match negate(c) {
        Some(v) if !v.is_empty() => v,
        _ => {
            let mut o = vec!['!', '('];
            o.extend_from_slice(c);
            o.push(')');
            o
        }
    }
}

/// `_lines(text, indent)`.
fn lines(text: &[char], indent: &[char]) -> Vec<char> {
    let mut out = vec![];
    for l in splitlines(text) {
        let l = strip(l);
        if !l.is_empty() {
            out.extend_from_slice(indent);
            out.extend_from_slice(l);
            out.push('\n');
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = clean[sp.0.min(clean.len())..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| sp.0 + p);
    let Some(opening) = opening else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let sh = shape();
    let n = &sh.names;
    let g = |hit: &[Option<usize>], k: &str| group(&clean, hit, n[k]).to_vec();
    let mut result = vec![];
    for hit in finditer(&sh, &clean, opening, end) {
        if squash(&g(&hit, "step1")) != squash(&g(&hit, "step2")) {
            continue;
        }
        let (lp, lb) = (g(&hit, "loop"), g(&hit, "label"));
        let pat = format!(r"\bgoto\s+(?:{}|{})\s*;", escape(&lp).iter().collect::<String>(), escape(&lb).iter().collect::<String>());
        if re(&pat).find_all(slice(&clean, opening, end)).len() != 2 {
            continue;
        }
        let indent = g(&hit, "indent");
        let mut inner = indent.clone();
        inner.extend("    ".chars());
        let raw = |k: &str| {
            let (a, b) = (hit[2 * n[k]].unwrap(), hit[2 * n[k] + 1].unwrap());
            source[a..b].to_vec()
        };
        let mut out: Vec<char> = vec![];
        let push = |o: &mut Vec<char>, s: &[char]| o.extend_from_slice(s);
        push(&mut out, &indent);
        out.extend("do {\n".chars());
        push(&mut out, &inner);
        out.extend("if ((".chars());
        push(&mut out, &not(&raw("first")));
        out.extend(") && (".chars());
        push(&mut out, &not(&raw("second")));
        out.extend(")) {\n".chars());
        push(&mut out, &inner);
        out.extend("    return ".chars());
        push(&mut out, strip(&raw("found")));
        out.extend(";\n".chars());
        push(&mut out, &inner);
        out.extend("}\n".chars());
        push(&mut out, &lines(&raw("step1"), &inner));
        push(&mut out, &lines(&raw("body"), &inner));
        push(&mut out, &indent);
        out.extend("} while (".chars());
        push(&mut out, &not(&raw("exit")));
        out.extend(");\n".chars());
        push(&mut out, &indent);
        out.extend("return ".chars());
        push(&mut out, strip(&raw("left")));
        out.extend(";\n".chars());
        let mut text = source[..hit[0].unwrap()].to_vec();
        text.extend(out);
        text.extend_from_slice(&source[hit[1].unwrap()..]);
        result.push((cs(FAMILY), text));
    }
    result.truncate(2);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_loop_repairs.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
