//! goto_join_argument_copy.py: a call's first argument copied into a local on every path that reaches its `goto` join.
//! Complete for every argument (no keep-Python domain).
use super::arm_argument_copy_join::after_declarations;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave3_m_util::{fullmatch, strip, sub};
use super::{cs, escape};
use crate::pyre::DOTALL;

type Text = Vec<char>;

const FAMILY: &str = "goto_join_argument_copy";
const COPY: &str = "join_arg";
const KEYWORDS: [&str; 13] = ["sizeof", "switch", "if", "for", "while", "return", "do", "case", "default", "goto", "break", "continue", "else"];
const NOT_LABELS: [&str; 10] = ["if", "while", "for", "switch", "return", "else", "do", "goto", "break", "continue"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn is_kw(t: &[char]) -> bool {
    KEYWORDS.contains(&st(t).as_str())
}

fn rfind_before(t: &[char], ch: char, end: usize) -> isize {
    (0..end.min(t.len())).rev().find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

fn find_from(t: &[char], ch: char, from: usize) -> isize {
    (from..t.len()).find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

/// `_declared_type(clean, part, arg)`.
fn declared_type(clean: &[char], part: &View, arg: &[char]) -> Option<Text> {
    let a = esc(arg);
    let local = re_m(&format!(r"^[ \t]*((?:{IDENT}[ \t]+)*{IDENT}[ \t]*\**)[ \t]*{a}[ \t]*;")).search(slice(clean, part.opening, part.end), 0);
    let mut found: Option<Text> = None;
    let mut used_local = false;
    if let Some(m) = &local {
        let region = slice(clean, part.opening, part.end);
        let ty = group(region, m, 1);
        let first: Text = ty.iter().copied().take_while(|c| !crate::scan::py_isspace(*c)).collect();
        if !is_kw(&first) {
            found = Some(ty.to_vec());
            used_local = true;
        }
    }
    if !used_local {
        let head = slice(clean, 0, part.opening);
        let signature: &[char] = if head.contains(&')') {
            let from = (rfind_before(head, '(', head.len()) + 1) as usize;
            let to = rfind_before(head, ')', head.len()) as usize;
            slice(head, from, to)
        } else {
            &[]
        };
        let pat = format!(r"\s*((?:{IDENT}\s+)*{IDENT}\s*\**)\s*{a}\s*");
        for piece in signature.split(|&c| c == ',') {
            if let Some(m) = fullmatch(&[&cs(&pat)], 0, piece) {
                found = Some(group(piece, &m, 1).to_vec());
            }
        }
    }
    let found = found?;
    if found.is_empty() {
        return None;
    }
    let f = strip(&found);
    let m = fullmatch(&[&cs(r"(.*?)\s*(\**)")], DOTALL, f)?;
    let base = group(f, &m, 1);
    let stars = group(f, &m, 2);
    let mut out = sub(&re(r"\s+"), &cs(" "), base, 0);
    if !stars.is_empty() {
        out.push(' ');
        out.extend_from_slice(stars);
    }
    Some(out)
}

/// `_insertion(clean, part, site, others)`.
fn insertion(clean: &[char], part: &View, site: usize, others: &[Text]) -> Option<usize> {
    let mut start = part.opening + 1;
    let labelish = re(&format!(r"(?<![\w.>])(?:case\b[^:;{{}}]*|default|{IDENT})[ \t]*:(?!:)"));
    for m in finditer(&labelish, clean, start, site) {
        let text = slice(clean, m[0].unwrap(), m[1].unwrap());
        let cut = text.iter().position(|&c| c == ':').unwrap_or(text.len());
        let first: Text = text[..cut].iter().copied().skip_while(|c| crate::scan::py_isspace(*c)).take_while(|c| !crate::scan::py_isspace(*c)).collect();
        if !NOT_LABELS.contains(&st(&first).as_str()) {
            start = m[1].unwrap();
        }
    }
    let region = slice(clean, start, site);
    for m in re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)")).find_all(region) {
        if others.contains(&group(region, &m, 1).to_vec()) {
            return Some(start + m[2].unwrap());
        }
    }
    None
}

/// `_place(clean, at, arg)`.
fn place(clean: &[char], at: usize, arg: &[char]) -> Text {
    let line = (rfind_before(clean, '\n', at) + 1) as usize;
    let lead = slice(clean, line, at);
    let mut out = cs(COPY);
    out.extend(cs(" = "));
    out.extend_from_slice(arg);
    out.push(';');
    if strip(lead).is_empty() {
        out.push('\n');
        out.extend_from_slice(lead);
    } else {
        out.push(' ');
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(&format!(r"\b{COPY}\b")).search(source, 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let label_re = re(&format!(r"({IDENT})[ \t]*:(?!:)\s*({IDENT})\s*\(\s*({IDENT})\s*(?=[,)])"));
    let jumps = re(r"(?:^|[;{}])\s*(?:goto|return|break|continue)\b[^;{}]*;$");
    for label in finditer(&label_re, clean, part.opening, part.end) {
        let label_name = group(clean, &label, 1).to_vec();
        let callee = group(clean, &label, 2);
        let arg = group(clean, &label, 3).to_vec();
        if is_kw(&label_name) || is_kw(callee) || is_kw(&arg) {
            continue;
        }
        let (l0, l1) = span(&label, 0);
        let (a0, a1) = span(&label, 3);
        let before = rstrip(slice(clean, part.opening + 1, l0));
        if let Some(&c) = before.last() {
            if !";{}".contains(c) {
                continue;
            }
        }
        let region = slice(clean, part.opening, part.end);
        let gotos = re(&format!(r"\bgoto\s+{}\s*;", esc(&label_name))).find_all(region);
        if gotos.len() < 2 {
            continue;
        }
        let Some(kind) = declared_type(clean, &part, &arg) else { continue };
        let call_end = find_from(clean, ';', l1);
        let to = if call_end < 0 { clean.len().saturating_sub(1) } else { call_end as usize };
        let mut others: Vec<Text> = vec![];
        let span_txt = slice(clean, a1, to);
        for m in re(IDENT).find_all(span_txt) {
            let w = group(span_txt, &m, 0).to_vec();
            if !is_kw(&w) && !others.contains(&w) {
                others.push(w);
            }
        }
        let mut sites: Vec<usize> = vec![];
        let mut ok = true;
        for g in &gotos {
            let at = part.opening + g[0].unwrap();
            match rstrip(slice(clean, 0, at)).last() {
                Some(c) if ";{}".contains(*c) => sites.push(at),
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        if jumps.search(before, 0).is_none() || before.last() == Some(&'}') {
            sites.push(l0);
        }
        let mut found: Vec<(String, Text)> = vec![];
        for beside in [true, false] {
            let mut edits: Vec<Edit> = vec![];
            for &site in &sites {
                let mut at = site;
                if beside {
                    if let Some(first) = insertion(clean, &part, site, &others) {
                        at = first;
                    }
                }
                edits.push((at, at, place(clean, at, &arg)));
            }
            edits.push((a0, a1, cs(COPY)));
            let at = after_declarations(clean, &part);
            let mut decl = cs("    ");
            decl.extend_from_slice(&kind);
            if kind.last() != Some(&'*') {
                decl.push(' ');
            }
            decl.extend(cs(COPY));
            decl.extend(cs(";\n"));
            edits.push((at, at, decl));
            edits.sort();
            let text = edit(source, &edits);
            if text != source && !found.iter().any(|(_, t)| *t == text) {
                found.push((FAMILY.to_string(), text));
            }
        }
        if !found.is_empty() {
            return found;
        }
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_join_argument_copy.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
