//! shared_assignment_inline.py: a local assigned the same expression in several places, read only where used.
//! `variants` is complete for every argument the Python accepts.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m, slice, span};
use super::{cs, escape};
use std::collections::BTreeSet;

const FAMILY: &str = "shared_assignment_inline";
const LIMIT: usize = 6;
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn fullmatch(p: &str, t: &[char]) -> bool {
    re(&format!(r"\A(?:{p})\Z")).search(t, 0).is_some()
}

fn replace_text(text: &[char], from: &str, to: &str) -> Text {
    let (f, t) = (cs(from), cs(to));
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(&f) {
            out.extend_from_slice(&t);
            i += f.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

/// `_plain`.
fn plain(expression: &[char]) -> bool {
    let spaced = replace_text(expression, " * ", " MUL ");
    if re(r"\+\+|--|\w\s*\(|(?<![=!<>])=(?!=)|(?&)(?![\s\d(])|\[|->|\*").search(&spaced, 0).is_some() {
        return false;
    }
    fullmatch(r"[\w\s()+\-*/%&|^~<>!]+", expression)
}

/// `_names`.
fn names(expression: &[char]) -> BTreeSet<Text> {
    let num = re(&format!(r"(?<![\w.]){NUMBER}(?!\w)"));
    let mut blanked = vec![];
    let mut at = 0;
    for m in finditer(&num, expression, 0, expression.len()) {
        blanked.extend_from_slice(&expression[at..m[0].unwrap()]);
        blanked.push(' ');
        at = m[1].unwrap();
    }
    blanked.extend_from_slice(&expression[at..]);
    let id = re(IDENT_P);
    finditer(&id, &blanked, 0, blanked.len())
        .iter()
        .map(|m| blanked[m[0].unwrap()..m[1].unwrap()].to_vec())
        .filter(|n| *n != cs("MUL"))
        .collect()
}
const IDENT_P: &str = IDENT;

fn mentions(clean: &[char], local: &[char], start: usize, end: usize) -> Vec<usize> {
    let r = re(&format!(r"(?<![\w.>]){}\b", esc(local)));
    let t = slice(clean, start, end);
    finditer(&r, t, 0, t.len()).iter().map(|m| m[0].unwrap()).collect()
}

fn assignments_to(clean: &[char], name: &[char], start: usize, end: usize) -> Vec<usize> {
    let n = esc(name);
    let r = re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)|(?&)\s*{n}\b"
    ));
    let t = slice(clean, start, end);
    finditer(&r, t, 0, t.len()).iter().map(|m| m[0].unwrap() + start).collect()
}

/// `_drop_empty_ifs`.
fn drop_empty_ifs(text: &[char], name: &[char]) -> Text {
    let mut text = text.to_vec();
    let if_rx = re_m(r"^[ \t]*if[ \t]*\(");
    let cond_rx = re(r"\w\s*\(|(?<![=!<>])=(?!=)|\+\+|--");
    let tail_rx = re(r"\s*\{\s*\}(?:\s*else\s*\{\s*\}|(?!\s*else))");
    loop {
        let Some(part) = view(&text, name) else { return text };
        let clean = &part.clean;
        let region = slice(clean, part.opening, part.end);
        let mut changed = false;
        for hit in finditer(&if_rx, region, 0, region.len()) {
            let start = part.opening + hit[0].unwrap();
            let opening = part.opening + hit[1].unwrap() - 1;
            let Some(closing) = close(clean, opening, '(', ')') else { continue };
            let condition = slice(clean, opening, closing);
            if cond_rx.search(&condition[1..condition.len() - 1], 0).is_some() {
                continue;
            }
            let Some(tail) = tail_rx.match_at(slice(clean, closing, part.end), 0) else { continue };
            let stop = closing + tail[1].unwrap();
            let line_end = (stop..clean.len()).find(|&i| clean[i] == '\n');
            let cut = match line_end {
                Some(le) if slice(clean, stop, le).iter().all(|&c| crate::scan::py_isspace(c)) => le + 1,
                _ => stop,
            };
            let mut out = slice(&text, 0, start).to_vec();
            out.extend_from_slice(slice(&text, cut, text.len()));
            text = out;
            changed = true;
            break;
        }
        if !changed {
            return text;
        }
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let (clean, base, end) = (&part.clean, part.opening + 1, part.end);
    let head = &clean[..part.opening];
    let signature: Text = match head.iter().rposition(|&c| c == ')') {
        Some(r) => {
            let o = head[..=r].iter().rposition(|&c| c == '(').map_or(0, |i| i + 1);
            if o <= r { head[o..r].to_vec() } else { vec![] }
        }
        None => vec![],
    };
    let id = re(IDENT);
    let parameters: BTreeSet<Text> = finditer(&id, &signature, 0, signature.len()).iter().map(|m| signature[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let mut declared: Vec<(Text, Vec<(usize, usize)>)> = vec![];
    let decl_rx = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t*]*?[ \t*]({IDENT})[ \t]*;[ \t]*\n"));
    let region = slice(clean, base, end);
    for hit in finditer(&decl_rx, region, 0, region.len()) {
        let nm = region[hit[2].unwrap()..hit[3].unwrap()].to_vec();
        let sp = (base + hit[0].unwrap(), base + hit[1].unwrap());
        match declared.iter_mut().find(|(n, _)| *n == nm) {
            Some((_, v)) => v.push(sp),
            None => declared.push((nm, vec![sp])),
        }
    }
    let mut known: BTreeSet<Text> = declared.iter().map(|(n, _)| n.clone()).collect();
    known.extend(parameters);
    let mut result: Vec<(String, Text)> = vec![];
    for (local, lines) in &declared {
        if lines.len() != 1 {
            continue;
        }
        let pattern = re_m(&format!(r"^[ \t]*{}[ \t]*=(?!=)[ \t]*([^;{{}}=\n][^;{{}}\n]*);[ \t]*\n", esc(local)));
        let assigns = finditer(&pattern, clean, base, end);
        if assigns.len() < 2 {
            continue;
        }
        let mut expressions: Vec<Text> = vec![];
        for m in &assigns {
            let raw = &clean[m[2].unwrap()..m[3].unwrap()];
            let mut joined: Text = vec![];
            for word in raw.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
                if !joined.is_empty() {
                    joined.push(' ');
                }
                joined.extend_from_slice(word);
            }
            if !expressions.contains(&joined) {
                expressions.push(joined);
            }
        }
        if expressions.len() != 1 {
            continue;
        }
        let expression = expressions.pop().unwrap();
        let nm = names(&expression);
        if !plain(&expression) || nm.is_empty() || nm.contains(local) {
            continue;
        }
        let first = assigns.iter().map(|m| m[0].unwrap()).min().unwrap();
        if !nm.is_subset(&known) {
            continue;
        }
        let mut ok = true;
        for n in &nm {
            let writes = assignments_to(clean, n, base, end);
            if writes.len() > 1 || (!writes.is_empty() && writes[0] > first) {
                ok = false;
            }
        }
        if !ok {
            continue;
        }
        let spans: BTreeSet<(usize, usize)> = assigns.iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
        let mut reads: Vec<(usize, usize)> = vec![];
        let tail_rx = re(r"\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\s*(?:\+\+|--)");
        let pre_rx = re(r"(?:\+\+|--|(?&))\s*$");
        for m in mentions(clean, local, base, end) {
            let at = base + m;
            if spans.iter().any(|&(s, e)| s <= at && at < e) || lines.iter().any(|&(s, e)| s <= at && at < e) {
                continue;
            }
            let tail = slice(clean, at + local.len(), at + local.len() + 3);
            if tail_rx.match_at(tail, 0).is_some() || pre_rx.search(slice(clean, at.saturating_sub(3), at), 0).is_some() {
                ok = false;
            }
            reads.push((at, at + local.len()));
        }
        if !ok || reads.is_empty() {
            continue;
        }
        let bare = fullmatch(r"\w+", &expression);
        let (before_rx, after_rx) = (re(r"[(,]\s*$"), re(r"\s*[,)]"));
        let mut wrapped = cs("(");
        wrapped.extend_from_slice(&expression);
        wrapped.push(')');
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for &(s, e) in &reads {
            let whole_arg = before_rx.search(&clean[..s], 0).is_some() && after_rx.match_at(&clean[e..], 0).is_some();
            edits.push((s, e, if bare || whole_arg { expression.clone() } else { wrapped.clone() }));
        }
        edits.extend(spans.iter().map(|&(s, e)| (s, e, vec![])));
        edits.extend(lines.iter().map(|&(s, e)| (s, e, vec![])));
        let inlined = edit(source, &edits);
        let cleaned = drop_empty_ifs(&inlined, name);
        for text in [cleaned, inlined] {
            if text != source && result.iter().all(|(_, t)| *t != text) {
                result.push((FAMILY.to_string(), text));
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_assignment_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
