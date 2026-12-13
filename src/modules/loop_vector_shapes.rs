//! loop_vector_shapes.py: loop and vector-update shapes that decide KMC gcc 2.7.2's scheduling over whole loop bodies.
use super::csource::{blank, find, strip};
use super::wave3_m_util::{finditer, grp, join, span};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use std::collections::BTreeSet;

const ID: &str = r"[A-Za-z_]\w*";
type Text = Vec<char>;
type Cand = (&'static str, Text);

fn re(p: &str, flags: u32) -> Regex { rx(&[&cs(p)], flags) }
fn st(x: &[char]) -> String { x.iter().collect() }
fn find_word(w: &str, t: &[char]) -> bool { re(&format!(r"\b{w}\b"), 0).search(t, 0).is_some() }
fn sl(t: &[char], a: usize, b: usize) -> &[char] { if a >= b || a >= t.len() { &t[0..0] } else { &t[a..b.min(t.len())] } }

fn walk() -> Regex {
    re(&format!(r"for\s*\(\s*({ID})\s*=\s*0\s*,\s*({ID})\s*=\s*({ID})\s*;([^;{{}}]*);\s*(?:\1\s*\+\+\s*,\s*\2\s*\+\+|\2\s*\+\+\s*,\s*\1\s*\+\+)\s*\)\s*\{{"), 0)
}
fn decl() -> Regex {
    re(&format!(r"^([ \t]*)((?!const\b|return\b|struct\b(?=\s*{{))(?:struct\s+)?{ID})\s*\*\s*({ID})\s*;"), MULTILINE)
}
fn update() -> Regex { re(&format!(r"^([ \t]*)([^;\n{{}}=]*?)\.({ID})\s*([-+*])=\s*([^;\n]+);[ \t]*$"), MULTILINE) }

fn matching(clean: &[char], at: usize) -> isize {
    let mut depth = 0i64;
    for i in at..clean.len() {
        if clean[i] == '{' { depth += 1; } else if clean[i] == '}' { depth -= 1; if depth == 0 { return i as isize; } }
    }
    -1
}

fn body_of(source: &[char], name: &[char]) -> Option<((usize, usize), Text, usize)> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    if re(r"^\s*#", MULTILINE).search(sl(&clean, sp.0, sp.1), 0).is_some() { return None; }
    Some((sp, clean, opening))
}

fn indexed_loops(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Cand> {
    let mut out = vec![];
    for m in finditer(&walk(), clean, opening, end) {
        let (k, p, base, cond) = (grp(clean, &m, 1).unwrap(), grp(clean, &m, 2).unwrap(), grp(clean, &m, 3).unwrap(), grp(clean, &m, 4).unwrap());
        if p == base || k == p || k == base || !find_word(&st(p), cond) { continue; }
        let (ms, me) = span(&m, 0);
        let close = matching(clean, me - 1);
        let ps = st(p);
        if close < 0 || re(&format!(r"\b{ps}\s*(?:\+\+|--|[-+]?=(?!=))|(?:\+\+|--)\s*{ps}\b"), 0).search(sl(clean, me, close as usize), 0).is_some() { continue; }
        let element = format!("{}[{}]", st(base), st(k));
        let new_cond = sub_lit(&re(&format!(r"\b{ps}\s*->"), 0), cond, &cs(&format!("{element}.")));
        let new_cond = sub_lit(&re(&format!(r"\b{ps}\b"), 0), &new_cond, &cs(&format!("(&{element})")));
        let ls = (0..ms).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1);
        let tail = &source[ls..];
        let n = tail.iter().take_while(|&&c| c == ' ' || c == '\t').count();
        let indent = st(&tail[..n]);
        let head = format!("for ({} = 0;{}; {}++) {{\n{indent}    {ps} = &{element};", st(k), st(&new_cond), st(k));
        out.push(("indexed_pointer_loop", join(&[&source[..ms], &cs(&head), &source[me..]])));
    }
    out
}

fn sub_lit(r: &Regex, t: &[char], repl: &[char]) -> Text { super::wave3_m_util::sub(r, repl, t, 0) }

fn only_read(body: &[char], var: &str) -> bool {
    let through = format!(r"(?:\b{var}\s*->\s*{ID}(?:\s*\.\s*{ID}|\s*\[[^\]]*\])*|\*\s*{var}\b|\b{var}\s*\[[^\]]*\])");
    if re(&format!(r"{through}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)"), 0).search(body, 0).is_some()
        || re(&format!(r"{through}\s*(?:\+\+|--)"), 0).search(body, 0).is_some()
        || re(&format!(r"(?:\+\+|--)\s*{through}"), 0).search(body, 0).is_some() { return false; }
    if re(&format!(r"(?&)\s*{var}\s*->"), 0).search(body, 0).is_some() { return false; }
    let keywords: BTreeSet<&str> = ["if", "while", "for", "switch", "return", "sizeof"].into_iter().collect();
    let arrow = re(&format!(r"\b{var}\s*->\s*{ID}(?:\s*\.\s*{ID})*(?!\s*[\[(])"), 0);
    for call in re(&format!(r"\b({ID})\s*\("), 0).find_all(body) {
        if keywords.contains(st(grp(body, &call, 1).unwrap()).as_str()) { continue; }
        let (mut depth, mut i) = (1i64, call[1].unwrap());
        let cend = i;
        while i < body.len() && depth != 0 {
            depth += match body[i] { '(' => 1, ')' => -1, _ => 0 };
            i += 1;
        }
        let args = sub_lit(&arrow, sl(body, cend, i - 1), &cs("v_"));
        if find_word(var, &args) { return false; }
    }
    re(&format!(r"\b{var}\s*->|\b{var}\s*\["), 0).search(body, 0).is_some()
}

fn const_pointers(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Cand> {
    let body = sl(clean, opening, end);
    let names: Vec<(usize, Text)> = finditer(&decl(), clean, opening, end).into_iter()
        .filter(|m| only_read(body, &st(grp(clean, m, 3).unwrap())))
        .map(|m| (m[4].unwrap(), grp(clean, &m, 2).unwrap().to_vec())).collect();
    let marked = |group: &[&(usize, Text)]| -> Text {
        let mut text = source.to_vec();
        let mut g: Vec<usize> = group.iter().map(|m| m.0).collect();
        g.sort_by(|a, b| b.cmp(a));
        for at in g { text = join(&[&text[..at], &cs("const "), &text[at..]]); }
        text
    };
    let mut out: Vec<Cand> = vec![];
    // A table and the pointers walking it share one element type and go `const` together.
    let mut by_type: Vec<(Text, Vec<&(usize, Text)>)> = vec![];
    for m in &names {
        match by_type.iter_mut().find(|(k, _)| *k == m.1) { Some(e) => e.1.push(m), None => by_type.push((m.1.clone(), vec![m])) }
    }
    for (_, group) in &by_type {
        if 1 < group.len() && group.len() < names.len() { out.push(("const_walked_pointer", marked(group))); }
    }
    for m in &names { out.push(("const_walked_pointer", join(&[&source[..m.0], &cs("const "), &source[m.0..]]))); }
    if names.len() > 1 {
        let mut text = source.to_vec();
        for m in names.iter().rev() { text = join(&[&text[..m.0], &cs("const "), &text[m.0..]]); }
        out.push(("const_walked_pointer", text));
    }
    out
}

fn vector_updates(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Cand> {
    let mut out = vec![];
    let lines = finditer(&update(), clean, opening, end);
    for w in lines.windows(3) {
        let group = [&w[0], &w[1], &w[2]];
        let (a, c) = (&w[0], &w[2]);
        if [(&w[0], &w[1]), (&w[1], &w[2])].iter().any(|(x, y)| sl(clean, x[1].unwrap(), y[0].unwrap()) != ['\n']) { continue; }
        let target = strip(grp(clean, a, 2).unwrap()).to_vec();
        if target.is_empty() || group.iter().any(|x| strip(grp(clean, x, 2).unwrap()) != target.as_slice() || grp(clean, x, 4) != grp(clean, a, 4)) { continue; }
        let fields: Vec<&[char]> = group.iter().map(|x| grp(clean, x, 3).unwrap()).collect();
        let distinct: BTreeSet<&[char]> = fields.iter().copied().collect();
        if distinct.len() != 3 || re(r"\+\+|--|\(", 0).search(&target, 0).is_some() { continue; }
        let root = re(ID, 0).match_at(&target, 0);
        let operands: Vec<Text> = group.iter().map(|x| strip(&source[x[10].unwrap()..x[11].unwrap()]).to_vec()).collect();
        if let Some(r) = &root {
            let rt = st(&target[..r[1].unwrap()]);
            if operands.iter().any(|o| find_word(&rt, o)) { continue; }
        }
        let (indent, op) = (st(grp(clean, a, 1).unwrap()), st(grp(clean, a, 4).unwrap()));
        let names = ["vx_", "vy_", "vz_"];
        let lhs: Vec<String> = group.iter().map(|x| format!("{}.{}", st(strip(&source[x[4].unwrap()..x[5].unwrap()])), st(grp(clean, x, 3).unwrap()))).collect();
        let ops: Vec<String> = operands.iter().map(|o| st(o)).collect();
        let sums = (0..3).map(|i| format!("{indent}    __typeof__({0}) {1} = {0} {op} ({2});", lhs[i], names[i], ops[i])).collect::<Vec<_>>().join("\n");
        let stores = (0..3).map(|i| format!("{indent}    {} = {};", lhs[i], names[i])).collect::<Vec<_>>().join("\n");
        let block = format!("{indent}{{\n{sums}\n{stores}\n{indent}}}");
        let (a0, c1) = (a[0].unwrap(), c[1].unwrap());
        out.push(("vector_update_temps", join(&[&source[..a0], &cs(&block), &source[c1..]])));
        let terms = (0..3).map(|i| format!("{indent}    __typeof__({}) {}t = {};", lhs[i], names[i], ops[i])).collect::<Vec<_>>().join("\n");
        let sums2 = (0..3).map(|i| format!("{indent}    __typeof__({0}) {1} = {0} {op} {1}t;", lhs[i], names[i])).collect::<Vec<_>>().join("\n");
        let block2 = format!("{indent}{{\n{terms}\n{sums2}\n{stores}\n{indent}}}");
        out.push(("vector_update_temps", join(&[&source[..a0], &cs(&block2), &source[c1..]])));
    }
    out
}

/// `variants(source, name, arch='mips', asm='', header='')`.
pub fn variants(source: &[char], name: &[char], arch: &[char]) -> Vec<(Text, Text)> {
    if arch != cs("mips").as_slice() { return vec![]; }
    let Some((sp, clean, opening)) = body_of(source, name) else { return vec![] };
    let end = sp.1;
    if re(r"\bvolatile\b", 0).search(sl(&clean, opening, end), 0).is_some() { return vec![]; }
    let mut result = indexed_loops(source, &clean, opening, end);
    result.extend(const_pointers(source, &clean, opening, end));
    result.extend(vector_updates(source, &clean, opening, end));
    result.into_iter().take(24).map(|(f, t)| (cs(f), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_vector_shapes.variants" => {
            let arch = if a.len() > 2 { text(a[2]) } else { cs("mips") };
            let r = variants(&text(a[0]), &text(a[1]), &arch);
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
