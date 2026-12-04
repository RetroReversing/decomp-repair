//! one_goto_run_copy.py: a labelled run that ends in `return`, copied over ONE of the `goto`s into it.
//! Public: [`variants`]`(source, name)` (`[(family, text)]`), [`body`] (the blanked source and the statement arena).
//! Complete for every argument.
use super::csource::{blank, find, strip};
use super::goto_structure_repairs::{indent_of, paths, Arena, St, TI};
use super::pattern_repairs::{close, lstrip, re, re_m, rstrip, slice};
use super::wave21a_util::dedup;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "one_goto_run_copy";
const LIMIT: usize = 8;
/// Characters of the copied run.
const MAX_RUN: usize = 800;
const IDENT: &str = r"[A-Za-z_]\w*";

fn declaration() -> crate::pyre::Regex {
    re(&format!(
        r"\s*(?!return\b|goto\b|sizeof\b){IDENT}(?:\s+|\s*\*+\s*)\(?\s*\*?\s*{IDENT}\s*(?:[\[=;,]|\)\s*\()"
    ))
}

/// `body(source, name)`: the blanked source, the arena and the root list of the body's statements, `None` where Python
/// answers `None` (no function, no body, a directive or `&&` label address, or unparsable).
pub fn body(source: &[char], name: &[char]) -> Option<(Text, Arena, usize)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let region = slice(&clean, span.0, span.1);
    let n: String = escape(name).iter().collect();
    let head = re(&format!(r"\b{n}\s*\(")).search(region, 0);
    let opening = match head {
        Some(h) => (span.0 + h[0].unwrap()..span.1.min(clean.len())).find(|&i| clean[i] == '{'),
        None => None,
    }?;
    let closing = close(&clean, opening, '{', '}')?;
    let inside = slice(&clean, opening, closing);
    if re_m(r"^\s*#").search(inside, 0).is_some()
        || re(r"[=(,{]\s*&&|\b(?:__LINE__|__COUNTER__|asm|__asm__)\b").search(inside, 0).is_some()
    {
        return None;
    }
    let mut a = Arena { sts: vec![], lists: vec![] };
    let root = a.parse(&clean, opening + 1, closing - 1).ok()?;
    Some((clean, a, root))
}

/// `declares(clean, statement)`.
pub fn declares(clean: &[char], s: &St) -> bool {
    s.kind == "simple" && declaration().match_at(slice(clean, s.start, s.end), 0).is_some()
}

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `inner_declarations(clean, stmts)`.
pub fn inner_declarations(clean: &[char], a: &Arena, stmts: &[usize]) -> BTreeSet<Text> {
    let mut names = BTreeSet::new();
    for (s, _) in a.walked(stmts) {
        for part in a.children(s) {
            for &inner in &a.lists[part.list] {
                if declares(clean, &a.sts[inner]) {
                    names.extend(idents(slice(clean, a.sts[inner].start, a.sts[inner].end)));
                }
            }
        }
    }
    names
}

/// `_runs(clean, stmts)`: `(run, gotos)` for each labelled run that ends in `return` and has at least two `goto`s.
pub fn runs(clean: &[char], a: &Arena, root: usize) -> Vec<(Vec<usize>, Vec<usize>)> {
    let stmts = a.lists[root].clone();
    let hidden = inner_declarations(clean, a, &stmts);
    let ret = re(r"\s*return\b");
    let mut all: Vec<(usize, Vec<TI>)> = vec![];
    paths(a, root, &[], &mut all);
    let mut out = vec![];
    for (label, trail) in all {
        if a.sts[label].kind != "label" {
            continue;
        }
        let last = trail[trail.len() - 1];
        let rest = &a.lists[last.list][last.idx + 1..];
        let Some(end) = rest.iter().position(|&s| a.sts[s].kind == "simple" && ret.match_at(slice(clean, a.sts[s].start, a.sts[s].end), 0).is_some()) else {
            continue;
        };
        let run: Vec<usize> = rest[..=end].to_vec();
        let gotos: Vec<usize> = a.gotos(&stmts, a.sts[label].name.as_deref()).into_iter().map(|x| x.0).collect();
        if gotos.len() < 2 || !a.labels(&run).is_empty() || a.sts[run[run.len() - 1]].end - a.sts[run[0]].start > MAX_RUN {
            continue;
        }
        if a.walked(&run).iter().any(|&(s, _)| matches!(a.sts[s].kind, "case" | "goto" | "jump") || declares(clean, &a.sts[s])) {
            continue;
        }
        let used = idents(slice(clean, a.sts[run[0]].start, a.sts[run[run.len() - 1]].end));
        if used.iter().any(|w| hidden.contains(w)) {
            continue;
        }
        out.push((run, gotos));
    }
    out
}

fn startswith(row: &[char], base: &[char]) -> bool {
    row.len() >= base.len() && row[..base.len()] == *base
}

fn is_blank(t: &[char]) -> bool {
    rstrip(t).is_empty()
}

fn copy(source: &[char], a: &Arena, run: &[usize], goto: usize) -> Text {
    let first = a.sts[run[0]].start;
    let last = a.sts[run[run.len() - 1]].end;
    let line = source[..first.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let base = indent_of(source, first);
    let from = if is_blank(&source[line..first]) { line } else { first };
    let text = &source[from..last.min(source.len())];
    let rows: Vec<Text> = text
        .split(|&c| c == '\n')
        .map(|row| if startswith(row, &base) { row[base.len()..].to_vec() } else { lstrip(row).to_vec() })
        .collect();
    let g = &a.sts[goto];
    let indent = indent_of(source, g.start);
    let gline = source[..g.start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let before = rstrip(&source[..g.start]);
    let braced = matches!(before.last(), Some('{' | ';' | '}'));
    let replacement: Text = if braced && is_blank(&source[gline..g.start]) {
        let mut sep = vec!['\n'];
        sep.extend_from_slice(&indent);
        let mut o = vec![];
        for (k, r) in rows.iter().enumerate() {
            if k > 0 {
                o.extend_from_slice(&sep);
            }
            o.extend_from_slice(r);
        }
        o
    } else {
        let mut o = cs("{ ");
        let mut firstrow = true;
        for r in &rows {
            let s = strip(r);
            if s.is_empty() {
                continue;
            }
            if !firstrow {
                o.push(' ');
            }
            firstrow = false;
            o.extend_from_slice(s);
        }
        o.extend_from_slice(&cs(" }"));
        o
    };
    let mut out = source[..g.start].to_vec();
    out.extend_from_slice(&replacement);
    out.extend_from_slice(&source[g.end.min(source.len())..]);
    out
}

/// `variants(source, name)`: each labelled `return` run written over one of its `goto`s, the last `goto` first.
pub fn variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    let Some((clean, a, root)) = body(source, name) else { return vec![] };
    let mut children = vec![];
    for (run, mut gotos) in runs(&clean, &a, root) {
        gotos.sort_by_key(|&g| std::cmp::Reverse(a.sts[g].start));
        for g in gotos {
            children.push(copy(source, &a, &run, g));
        }
    }
    dedup(children).into_iter().take(LIMIT).map(|t| (FAMILY, t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "one_goto_run_copy.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let r = variants(&text(a[0]), &text(a[1]));
            Some(super::wave21a_util::encode(&r))
        }
        _ => None,
    }
}
