//! post_loop_counter_stage.py: an accumulator read after its loop, staged in the loop's counter. Complete for every argument.
use super::csource::strip;
use super::integer_repair_support::{decl_regex, edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, lstrip, re, slice, slice_from, span};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;

const FAMILY: &str = "post_loop_counter_stage";
const LIMIT: usize = 6;

fn mentions(name: &[char]) -> Regex { re(&format!(r"(?<![\w.>]){}\b", esc(name))) }
fn esc(t: &[char]) -> String { escape(t).iter().collect() }

/// `_updated(body, acc)`.
fn updated(body: &[char], acc: &[char]) -> bool {
    let name = esc(acc);
    if re(&format!(r"(?<![\w.>]){name}\s*[-+*&|^]=")).search(body, 0).is_some() { return true; }
    let sets = re(&format!(r"(?<![\w.>]){name}\s*=(?!=)")).find_all(body);
    if sets.is_empty() { return false; }
    let starts: Vec<usize> = sets.iter().map(|m| m[0].unwrap()).collect();
    mentions(acc).find_all(body).iter().any(|m| !starts.contains(&m[0].unwrap()))
}

/// `_counter_dead_after(clean, start, end, counter)`.
fn counter_dead_after(clean: &[char], start: usize, end: usize, counter: &[char]) -> bool {
    if start > end { return true; }
    let t = slice(clean, 0, end);
    let Some(hit) = mentions(counter).search(t, start) else { return true };
    re(r"\s*=(?!=)").match_at(slice(clean, hit[1].unwrap(), end), 0).is_some()
}

/// `_reads(statement, acc)`: `(start, end, expression)` to stage.
fn reads(statement: &[char], acc: &[char]) -> Vec<(usize, usize, Text)> {
    let name = esc(acc);
    let mut found = vec![];
    let number = r"(?:0[xX][0-9a-fA-F]+|\d+)[uU]?";
    if let Some(m) = re(&format!(r"\(\s*{name}\s*&\s*{number}\s*\)")).search(statement, 0) {
        let (s, e) = span(&m, 0);
        found.push((s, e, strip(slice(statement, s + 1, e - 1)).to_vec()));
    } else if let Some(m) = re(&format!(r"(?<![\w.>]){name}\s*&\s*{number}\b")).search(statement, 0) {
        let (s, e) = span(&m, 0);
        found.push((s, e, strip(&statement[s..e]).to_vec()));
    }
    let bare = mentions(acc).find_all(statement);
    if bare.len() == 1 { found.push((bare[0][0].unwrap(), bare[0][1].unwrap(), acc.to_vec())); }
    found
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let decl = decl_regex();
    let word = re(r"(?:[su]32|int|unsigned\s+int|signed\s+int)$");
    let mut words: Vec<Text> = vec![];
    for h in decl.find_all(body) {
        let ty = strip(group(body, &h, 1));
        if word.match_at(ty, 0).is_some() {
            let n = group(body, &h, 2).to_vec();
            if !words.contains(&n) { words.push(n); }
        }
    }
    let for_zero = re(&format!(r"\bfor\s*\(\s*(?P<c>{IDENT})\s*=\s*0\s*[;,]"));
    let gc = for_zero.names["c"];
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    for lp in finditer(&for_zero, clean, part.opening, part.end) {
        let counter = group(clean, &lp, gc).to_vec();
        if !words.contains(&counter) { continue; }
        let (ls, le) = span(&lp, 0);
        let paren = ls + slice(clean, ls, le).iter().position(|&c| c == '(').unwrap();
        let Some(header_end) = close_paren(clean, paren) else { continue };
        let Some(brace) = re(r"\s*\{").match_at(slice(clean, header_end, part.end), 0) else { continue };
        let opening = header_end + brace[1].unwrap() - 1;
        let Some(loop_end) = close(clean, opening, '{', '}') else { continue };
        if loop_end > part.end { continue; }
        let loop_body = slice(clean, opening, loop_end);
        let stmt = re(r"\s*").match_at(slice(clean, loop_end, part.end), 0).unwrap();
        let stmt_start = loop_end + stmt[1].unwrap();
        let Some(stmt_end) = re(r"[;{]").search(slice(clean, 0, part.end), stmt_start) else { continue };
        let se = stmt_end[0].unwrap();
        let statement = slice(clean, stmt_start, se);
        let lead = lstrip(statement);
        let starts_bad = ["}", "for", "while", "do"].iter().any(|p| lead.starts_with(&cs(p)));
        if mentions(&counter).search(statement, 0).is_some() || starts_bad { continue; }
        if !counter_dead_after(clean, se, part.end.saturating_sub(1), &counter) { continue; }
        let before = slice(source, 0, stmt_start);
        let m = re(r"[^\n]*$").search(before, 0).unwrap();
        let ind = before[m[0].unwrap()..m[1].unwrap()].to_vec();
        let indent: Text = if strip(&ind).is_empty() { ind } else { vec![] };
        let mut accs: Vec<Text> = words.iter().filter(|w| **w != counter).cloned().collect();
        accs.sort();
        for acc in accs {
            if mentions(&acc).search(loop_body, 0).is_none() || !updated(loop_body, &acc) { continue; }
            for (start, end, expr) in reads(statement, &acc) {
                let mut ins = counter.clone();
                ins.extend(cs(" = "));
                ins.extend(expr);
                ins.extend(cs(";\n"));
                ins.extend_from_slice(&indent);
                let text = edit(source, &[(stmt_start, stmt_start, ins), (stmt_start + start, stmt_start + end, counter.clone())]);
                if text != source && !seen.contains(&text) {
                    seen.push(text.clone());
                    out.push((FAMILY.to_string(), text));
                }
                if out.len() >= LIMIT { return out; }
            }
        }
    }
    let _ = slice_from;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "post_loop_counter_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
