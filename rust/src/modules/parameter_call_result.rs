//! parameter_call_result.py: a call's result written back into the parameter it was computed from, as the game reused it.
use super::integer_repair_support::{address_taken, edit, view, View, INTEGER};
use super::pattern_repairs::{close, finditer, find_text, re, re_m, Edit};
use super::cs;
use crate::scan::py_isspace;

const FAMILY: &str = "parameter_call_result";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
type S = Vec<char>;

fn normalize(t: &[char]) -> S {
    t.split(|&c| py_isspace(c)).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(&' ')
}

fn word(name: &[char]) -> crate::pyre::Regex {
    re(&format!(r"\b{}\b", name.iter().collect::<String>()))
}

fn in_loop(body: &[char], at: usize) -> bool {
    if re(r"\bgoto\b").search(body, 0).is_some() {
        return true;
    }
    for lp in finditer(&re(r"\b(?:for|while|do)\b"), body, 0, at) {
        let opening = find_text(body, &cs("{"), lp[1].unwrap());
        let end = opening.and_then(|o| close(body, o, '{', '}'));
        if end.is_none_or(|e| e > at) {
            return true;
        }
    }
    false
}

struct Pair {
    span: (usize, usize),
    parameter: S,
    local: S,
}

fn pairs(part: &View) -> Vec<Pair> {
    let clean = &part.clean;
    let from = clean[..part.opening].iter().rposition(|&c| c == '(').unwrap_or(clean.len() - 1);
    let head = &clean[from..part.opening.max(from)];
    let mut parameters: Vec<(S, S)> = vec![];
    for h in finditer(&re(&format!(r"\b({INTEGER})\s+({IDENT})\s*(?=[,)])")), head, 0, usize::MAX) {
        let n = head[h[4].unwrap()..h[5].unwrap()].to_vec();
        let t = normalize(&head[h[2].unwrap()..h[3].unwrap()]);
        match parameters.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = t,
            None => parameters.push((n, t)),
        }
    }
    let body = part.body();
    let (mut found, mut used): (Vec<Pair>, Vec<S>) = (vec![], vec![]);
    let call_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({IDENT})\s*\(([^;{{}}]*)\)\s*;"));
    let ident = re(IDENT);
    for call in finditer(&call_re, body, 0, usize::MAX) {
        let local = body[call[2].unwrap()..call[3].unwrap()].to_vec();
        let ls: String = local.iter().collect();
        let decl = re_m(&format!(r"^[ \t]*({INTEGER})\s+{ls}\s*;[ \t]*\n")).search(body, 0);
        let Some(decl) = decl else { continue };
        if used.contains(&local) || parameters.iter().any(|(k, _)| *k == local) {
            continue;
        }
        let mentions = finditer(&word(&local), body, 0, usize::MAX);
        if mentions.iter().filter(|m| m[0].unwrap() < call[0].unwrap()).count() != 1 || address_taken(body, &local) {
            continue;
        }
        let args = &body[call[6].unwrap()..call[7].unwrap()];
        if word(&local).search(args, 0).is_some() || in_loop(body, call[0].unwrap()) {
            continue;
        }
        let dtype = normalize(&body[decl[2].unwrap()..decl[3].unwrap()]);
        for m in ident.find_all(args) {
            let argument = args[m[0].unwrap()..m[1].unwrap()].to_vec();
            let known = parameters.iter().find(|(k, _)| *k == argument).map(|(_, t)| t);
            if known == Some(&dtype)
                && !used.contains(&argument)
                && word(&argument).search(&body[call[1].unwrap()..], 0).is_none()
                && !address_taken(body, &argument)
            {
                found.push(Pair { span: (decl[0].unwrap(), decl[1].unwrap()), parameter: argument.clone(), local: local.clone() });
                used.push(argument);
                used.push(local.clone());
                break;
            }
        }
    }
    found.truncate(LIMIT);
    found
}

fn apply(part: &View, chosen: &[&Pair]) -> S {
    let base = part.opening + 1;
    let mut edits: Vec<Edit> = vec![];
    for p in chosen {
        let (start, end) = p.span;
        edits.push((base + start, base + end, vec![]));
        let ls: String = p.local.iter().collect();
        for hit in finditer(&re(&format!(r"(?<![.>])\b{ls}\b")), part.body(), 0, usize::MAX) {
            let (a, b) = (hit[0].unwrap(), hit[1].unwrap());
            if !(start <= a && a < end) {
                edits.push((base + a, base + b, p.parameter.clone()));
            }
        }
    }
    edit(&part.source, &edits)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some(part) = view(source, name) else { return vec![] };
    let ps = pairs(&part);
    let mut out = vec![];
    if ps.len() > 1 {
        out.push((cs(FAMILY), apply(&part, &ps.iter().collect::<Vec<_>>())));
    }
    for p in &ps {
        out.push((cs(FAMILY), apply(&part, &[p])));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "parameter_call_result.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
