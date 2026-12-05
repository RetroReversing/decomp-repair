//! dead_multiply_high.py: m2c's leftover high multiply, which nothing reads, taken out. Public: [`variants`]
//! (`callees` defaults to empty). Complete for every argument.
use super::callee_arity_trim;
use super::integer_repair_support::{edit, locals_for, refs, view, IDENT};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::{fullmatch, rfind_ch, strip};
use super::cs;
use crate::pyre::DOTALL;

type Text = Vec<char>;

const FAMILY: &str = "dead_multiply_high";

fn assignment() -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*(?:\(\s*[su]32\s*\)\s*)?(?:D?MULTU?_HI)\s*\("))
}

fn pure_text(t: &[char]) -> bool {
    let p = format!(
        r"(?!.*(?:\+\+|--|(?<![=!<>])=(?!=)))(?:(?!\b(?!(?:M2C_FIELD|sizeof)\b){IDENT}\s*\().)*"
    );
    fullmatch(&[&cs(&p)], DOTALL, t).is_some()
}

fn find_nl(t: &[char], from: usize) -> Option<usize> {
    (from..t.len()).find(|&i| t[i] == '\n')
}

/// `_statement(part, hit)`: (start, end) of the whole `T = MULT_HI(...);` statement with its line, or None.
fn statement(clean: &[char], end_of_part: usize, hit: &[Option<usize>]) -> Option<(usize, usize)> {
    let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
    let before = super::pattern_repairs::rstrip(&clean[..hs]);
    if let Some(&l) = before.last() {
        if !";{}".contains(l) {
            return None;
        }
    }
    let (mut depth, mut close) = (0i64, None);
    for at in he - 1..end_of_part {
        depth += (clean[at] == '(') as i64 - (clean[at] == ')') as i64;
        if depth == 0 {
            close = Some(at);
            break;
        }
    }
    let close = close?;
    let after = re(r"\s*;").match_at(clean, close + 1)?;
    if !pure_text(slice(clean, he, close)) {
        return None;
    }
    let (start, end) = (hs, after[1].unwrap());
    let line = rfind_ch(clean, '\n', 0, start).map_or(0, |p| p + 1);
    let newline = find_nl(clean, end);
    if let Some(nl) = newline {
        if strip(&clean[line..start]).is_empty() && strip(&clean[end..nl]).is_empty() {
            return Some((line, nl + 1));
        }
    }
    Some((start, end))
}

fn removed(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let hits_all = finditer(&assignment(), &part.clean, part.opening + 1, part.end);
    let mut edits: Vec<Edit> = vec![];
    for decl in locals_for(&part) {
        let dname = decl.name(&part);
        let hits: Vec<&Vec<Option<usize>>> =
            hits_all.iter().filter(|h| &part.clean[h[2].unwrap()..h[3].unwrap()] == dname).collect();
        if hits.is_empty() {
            continue;
        }
        let r: std::collections::BTreeSet<usize> = refs(&part, &decl).iter().map(|x| x.0).collect();
        let h: std::collections::BTreeSet<usize> = hits.iter().map(|h| h[2].unwrap()).collect();
        if r != h {
            continue;
        }
        let spans: Vec<Option<(usize, usize)>> = hits.iter().map(|h| statement(&part.clean, part.end, h)).collect();
        if spans.iter().any(|s| s.is_none()) {
            continue;
        }
        let (mut start, mut end) = (decl.start, decl.end);
        let line = rfind_ch(&part.clean, '\n', 0, start).map_or(0, |p| p + 1);
        if let Some(nl) = find_nl(&part.clean, end) {
            if strip(&part.clean[line..start]).is_empty() && strip(&part.clean[end..nl]).is_empty() {
                start = line;
                end = nl + 1;
            }
        }
        edits.push((start, end, vec![]));
        for s in spans.into_iter().flatten() {
            edits.push((s.0, s.1, vec![]));
        }
    }
    if edits.is_empty() {
        None
    } else {
        Some(edit(source, &edits))
    }
}

/// `variants(source, name, callees='')`.
pub fn variants(source: &[char], name: &[char], callees: &[char]) -> Vec<(String, Text)> {
    if !source.windows(3).any(|w| w == ['_', 'H', 'I']) {
        return vec![];
    }
    let mut out = vec![];
    let plain = removed(source, name).filter(|p| !p.is_empty());
    if let Some(p) = &plain {
        out.push((FAMILY.to_string(), p.clone()));
    }
    for (_, trimmed) in callee_arity_trim::variants(source, name, callees) {
        if let Some(child) = removed(&trimmed, name).filter(|c| !c.is_empty()) {
            if removed(source, name).as_ref() != Some(&child) {
                out.push((FAMILY.to_string(), child));
            }
        }
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_multiply_high.variants" => {
            let callees = a.get(2).map_or(vec![], |c| text(c));
            let r = variants(&text(a[0]), &text(a[1]), &callees);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
