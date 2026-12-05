//! arm_result_local.py: a local updated in place by each arm of an `if` / `else if` / `else` chain, stored once: the arms write a
//! result local of its own instead. Complete for every argument.
use super::integer_repair_support::{edit, view, View, IDENT, INTEGER};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{grp, strip};
use super::{cs, escape};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "arm_result_local";
const LIMIT: usize = 4;

fn st(t: &[char]) -> String { t.iter().collect() }

fn arm_re() -> crate::pyre::Regex {
    re(&format!(r"(\s*(?:\{{\s*)?)({IDENT})\s*([-+*&|^]|<<|>>)=\s*([^;{{}}]+?)\s*;(\s*(?:\}}\s*)?)"))
}

/// `_declaration(part, name)`: (start, end, type) of `type name;` as a statement of its own.
fn declaration(part: &View, name: &[char]) -> Option<(usize, usize, Text)> {
    let base = part.opening + 1;
    let r = re_m(&format!(r"^[ \t]*({INTEGER})\s+{}\b(?:\s*=[^;,]*)?;", st(&escape(name))));
    let region = slice(&part.clean, base, part.end);
    let found = r.search(region, 0)?;
    let ty = grp(region, &found, 1).unwrap();
    let mut norm = vec![];
    let mut last = 0;
    for m in re(r"\s+").find_all(ty) {
        norm.extend_from_slice(&ty[last..m[0].unwrap()]);
        norm.push(' ');
        last = m[1].unwrap();
    }
    norm.extend_from_slice(&ty[last..]);
    Some((base + found[0].unwrap(), base + found[1].unwrap(), norm))
}

/// `_names(text, name)`: spans of the occurrences of the local, not members of the same name.
fn names(text: &[char], name: &[char]) -> Vec<(usize, usize)> {
    let member = re(r"(?:->|\.)\s*$");
    re(&format!(r"\b{}\b", st(&escape(name)))).find_all(text).iter().map(|m| (m[0].unwrap(), m[1].unwrap()))
        .filter(|&(s, _)| member.search(&text[..s], 0).is_none()).collect()
}

fn operand(x: &[char]) -> Text {
    let x = strip(x);
    if super::wave3_m_util::fullmatch(&[&cs(&format!(r"-?(?:{IDENT}|\d+)"))], 0, x).is_some() { return x.to_vec(); }
    let mut o = vec!['('];
    o.extend_from_slice(x);
    o.push(')');
    o
}

fn fresh(part: &View) -> Option<Text> {
    let taken: Vec<Text> = re(IDENT).find_all(slice(&part.clean, part.opening, part.end)).iter()
        .map(|m| slice(&part.clean, part.opening, part.end)[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    ["result", "result_value", "arm_result"].iter().map(|c| cs(c)).find(|c| !taken.contains(c))
}

/// `_chain(clean, start, limit)`: the arms (their `_ARM` captures) and the end of the chain.
fn chain(clean: &[char], start: usize, limit: usize) -> Option<(Vec<Caps>, usize)> {
    let (if_re, arm, else_re) = (re(r"\bif\s*\("), arm_re(), re(r"\s*else\b"));
    let mut arms = vec![];
    let mut at = start;
    loop {
        let head = if_re.match_at(clean, at);
        let mut condition = false;
        if let Some(h) = &head {
            let stop = close_paren(clean, h[1].unwrap() - 1)?;
            condition = true;
            at = stop;
        }
        let a = arm.match_at(clean, at)?;
        if a[1].unwrap() > limit { return None; }
        at = a[1].unwrap();
        arms.push(a);
        if !condition { return Some((arms, at)); }
        let tail = else_re.match_at(slice(clean, at, limit), 0)?;
        at += tail[1].unwrap();
        while at < clean.len() && crate::scan::py_isspace(clean[at]) { at += 1; }
    }
}

/// `variants(source, name)`. Complete.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(part.body(), 0).is_some() { return vec![]; }
    let clean = &part.clean;
    let mut result = vec![];
    let else_before = re(r"\belse\s*$");
    for head in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let hs = head[0].unwrap();
        if else_before.search(&clean[..hs], 0).is_some() { continue; }
        let Some((arms, end)) = chain(clean, hs, part.end) else { continue };
        if arms.len() < 2 { continue; }
        let v = grp(clean, &arms[0], 2).unwrap().to_vec();
        if arms.iter().any(|a| grp(clean, a, 2).unwrap() != &v[..]) { continue; }
        let store_re = re(&format!(r"\s*([^;={{}}\n]+?)\s*=\s*{}\s*;", st(&escape(&v))));
        let store = store_re.match_at(clean, end);
        let declared = declaration(&part, &v);
        let fresh = fresh(&part);
        let (Some(store), Some(declared), Some(fresh)) = (store, declared, fresh) else { continue };
        let dst = grp(clean, &store, 1).unwrap();
        let dst_plain: Text = st(dst).replace("->", "").chars().collect();
        if st(dst).contains("==") || re(r"[<>!]").search(&dst_plain, 0).is_some() { continue; }
        let later = slice(clean, store[1].unwrap(), part.end);
        let assign = re(r"\s*=(?!=)");
        if names(later, &v).iter().any(|&(_, e)| assign.match_at(slice_from(later, e), 0).is_none()) { continue; }
        if arms.iter().any(|a| !names(grp(clean, a, 4).unwrap(), &v).is_empty()) { continue; }
        let mut edits = vec![];
        for a in &arms {
            let mut t = grp(clean, a, 1).unwrap().to_vec();
            t.extend_from_slice(&fresh);
            t.extend(" = ".chars());
            t.extend_from_slice(&v);
            t.push(' ');
            t.extend_from_slice(grp(clean, a, 3).unwrap());
            t.push(' ');
            t.extend(operand(grp(clean, a, 4).unwrap()));
            t.push(';');
            t.extend_from_slice(grp(clean, a, 5).unwrap());
            edits.push((a[0].unwrap(), a[1].unwrap(), t));
        }
        let mut t = dst.to_vec();
        t.extend(" = ".chars());
        t.extend_from_slice(&fresh);
        t.push(';');
        edits.push((store[2].unwrap(), store[1].unwrap(), t));
        let line_start = (0..declared.0).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1);
        let indent: Text = source[line_start..declared.0].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut ins = vec!['\n'];
        ins.extend(indent);
        ins.extend_from_slice(&declared.2);
        ins.push(' ');
        ins.extend_from_slice(&fresh);
        ins.push(';');
        edits.push((declared.1, declared.1, ins));
        result.push((cs(FAMILY), edit(source, &edits)));
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_result_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
