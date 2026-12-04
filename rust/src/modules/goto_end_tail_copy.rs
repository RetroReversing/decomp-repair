//! goto_end_tail_copy.py: a label whose run ends the function, copied out at each `goto` that jumps to it.
//! Public Python-named functions: `variants`. Statements come from `goto_structure_repairs::Arena`.
use super::csource::{blank, find, strip};
use super::goto_structure_repairs::{continuation, indent_of, paths, Arena, TI};
use super::pattern_repairs::{close, group, lstrip, re, re_m, rstrip};
use super::wave24a_util::esc;
use crate::scan::py_isspace;

type Text = Vec<char>;

const IDENT: &str = r"[A-Za-z_]\w*";
const FAMILY: &str = "goto_end_tail_copy";
const LIMIT: usize = 6;
const MAX_COPIED: usize = 4000;

fn cs(s: &str) -> Text {
    s.chars().collect()
}
fn is_loop(k: &str) -> bool {
    matches!(k, "do" | "while" | "for" | "switch")
}
fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}
fn declaration(t: &[char]) -> bool {
    re(&format!(r"\s*(?!return\b|goto\b|sizeof\b){IDENT}(?:\s+|\s*\*+\s*)\(?\s*\*?\s*{IDENT}\s*(?:[\[=;,]|\)\s*\()")).match_at(t, 0).is_some()
}
fn blank_str(t: &[char]) -> bool {
    t.iter().all(|&c| py_isspace(c))
}

/// `_function(source, name)`: the cleaned source and the parsed body of a `void` function.
fn function(source: &[char], name: &[char]) -> Option<(Text, Arena, usize)> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let head = re(&format!(r"\b{}\s*\(", esc(name))).search(&clean[sp.0..sp.1.min(clean.len())], 0)?;
    let at = sp.0 + head[0].unwrap();
    let semi = clean[..at].iter().rposition(|&c| c == ';').map_or(-1, |i| i as isize);
    let brace = clean[..at].iter().rposition(|&c| c == '}').map_or(-1, |i| i as isize);
    let before = &clean[(semi.max(brace) + 1) as usize..at];
    let before = super::csource::sub(&re_m(r"^\s*#.*$"), before, &[]);
    if re(r"\bvoid\b").search(&before, 0).is_none() || before.contains(&'*') {
        return None;
    }
    let opening = (at..sp.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let closing = close(&clean, opening, '{', '}').filter(|&e| e != 0)?;
    let body = &clean[opening..closing];
    if re_m(r"^\s*#").search(body, 0).is_some() || re(r"[=(,{]\s*&&|\b(?:__LINE__|__COUNTER__|asm|__asm__)\b").search(body, 0).is_some() {
        return None;
    }
    let mut a = Arena::empty();
    let root = a.parse(&clean, opening + 1, closing - 1).ok()?;
    Some((clean, a, root))
}

fn shadowed(a: &Arena, clean: &[char], stmts: &[usize], text: &[char]) -> bool {
    let names: Vec<Text> = idents(text);
    for (s, _) in a.walked(stmts) {
        for part in [&a.sts[s].then, &a.sts[s].other, &a.sts[s].body].into_iter().flatten() {
            for &inner in &a.lists[part.list] {
                let t = &clean[a.sts[inner].start..a.sts[inner].end];
                if a.sts[inner].kind == "simple" && declaration(t) && idents(t).iter().any(|n| names.contains(n)) {
                    return true;
                }
            }
        }
    }
    false
}

struct Run {
    label: usize,
    run: Vec<usize>,
    gotos: Vec<usize>,
}

fn runs(a: &Arena, clean: &[char], root: usize) -> Vec<Run> {
    let stmts = a.lists[root].clone();
    let mut all = vec![];
    paths(a, root, &[], &mut all);
    let mut out = vec![];
    for (label, trail) in all {
        if a.sts[label].kind != "label" {
            continue;
        }
        if trail.iter().any(|t| t.owner.map_or(false, |o| is_loop(a.sts[o].kind))) {
            continue;
        }
        let last = trail[trail.len() - 1];
        let inside = &a.lists[last.list];
        let run: Vec<usize> = inside[last.idx + 1..].to_vec();
        let gotos = a.gotos(&stmts, Some(a.name(label)));
        if run.is_empty() || gotos.is_empty() || !a.labels(&run).is_empty() {
            continue;
        }
        if a.walked(&run).iter().any(|&(s, _)| matches!(a.sts[s].kind, "case" | "goto" | "jump") || is_loop(a.sts[s].kind)) {
            continue;
        }
        if run.iter().any(|&s| a.sts[s].kind == "simple" && declaration(&clean[a.sts[s].start..a.sts[s].end])) {
            continue;
        }
        let mut end: Vec<TI> = trail[..trail.len() - 1].to_vec();
        end.push(TI { list: last.list, idx: inside.len() - 1, owner: None });
        if !continuation(a, clean, &end).is_empty() {
            continue;
        }
        if shadowed(a, clean, &stmts, &clean[a.sts[run[0]].start..a.sts[run[run.len() - 1]].end]) {
            continue;
        }
        out.push(Run { label, run, gotos: gotos.into_iter().map(|g| g.0).collect() });
    }
    out
}

fn join_words(lines: &[Text]) -> Text {
    let parts: Vec<Text> = lines.iter().map(|l| strip(l).to_vec()).filter(|l| !l.is_empty()).collect();
    let mut out = cs("{ ");
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.extend_from_slice(p);
    }
    out.extend(cs(" }"));
    out
}

fn copy(a: &Arena, source: &[char], r: &Run) -> Option<Text> {
    let run0 = &a.sts[r.run[0]];
    let runn = &a.sts[r.run[r.run.len() - 1]];
    let first = source[..run0.start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let base = indent_of(source, run0.start);
    let from = if blank_str(&source[first..run0.start]) { first } else { run0.start };
    let text = &source[from..runn.end];
    let mut lines: Vec<Text> = text.split(|&c| c == '\n').map(|line| if line.starts_with(&base) { line[base.len()..].to_vec() } else { lstrip(line).to_vec() }).collect();
    if lines.iter().map(|l| l.len()).sum::<usize>() * r.gotos.len() > MAX_COPIED {
        return None;
    }
    if re(r"\s*return\b").match_at(&source[runn.start..runn.end], 0).is_none() {
        lines.push(cs("return;"));
    }
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for &g in &r.gotos {
        let gs = &a.sts[g];
        let indent = indent_of(source, gs.start);
        let line = source[..gs.start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let replacement = if !blank_str(&source[line..gs.start]) {
            join_words(&lines)
        } else {
            let mut rep: Text = vec![];
            for (i, l) in lines.iter().enumerate() {
                if i > 0 {
                    rep.push('\n');
                    rep.extend_from_slice(&indent);
                }
                rep.extend_from_slice(l);
            }
            let before = rstrip(&source[..gs.start]);
            if !matches!(before.last(), Some('{') | Some(';') | Some('}')) {
                join_words(&lines)
            } else {
                rep
            }
        };
        edits.push((gs.start, gs.end, replacement));
    }
    let lb = &a.sts[r.label];
    let line = source[..lb.start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let start = if blank_str(&source[line..lb.start]) { line } else { lb.start };
    let end = lb.end + (source.get(lb.end) == Some(&'\n')) as usize;
    edits.push((start, end, vec![]));
    edits.sort();
    let mut source = source.to_vec();
    for (x, y, rep) in edits.into_iter().rev() {
        let mut t = source[..x].to_vec();
        t.extend(rep);
        t.extend_from_slice(&source[y.min(source.len())..]);
        source = t;
    }
    Some(source)
}

fn children_of(source: &[char], name: &[char]) -> Vec<Text> {
    let Some((clean, a, root)) = function(source, name) else { return vec![] };
    runs(&a, &clean, root).iter().filter_map(|r| copy(&a, source, r)).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let singles = children_of(source, name);
    if singles.is_empty() {
        return vec![];
    }
    let mut whole = singles[0].clone();
    for _ in 0..8 {
        let more = children_of(&whole, name);
        if more.is_empty() {
            break;
        }
        whole = more[0].clone();
    }
    let mut unique: Vec<Text> = vec![];
    for t in std::iter::once(whole).chain(singles) {
        if !unique.contains(&t) {
            unique.push(t);
        }
    }
    unique.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_end_tail_copy.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
