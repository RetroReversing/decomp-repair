//! clamp_chain_expression.py: a three-way clamp assigned to a local in every arm and then stored: the conditional expression.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, lstrip, re, rstrip, slice, slice_from, span, Edit};
use super::{cs, escape};
use crate::pyre::Regex;

const FAMILY: &str = "clamp_chain_expression";
const LIMIT: usize = 4;
const OPERAND: &str = r"[\w.>\s+*-]+";

type Text = Vec<char>;

fn full(p: &str) -> Regex {
    re(&format!(r"(?:{p})\Z"))
}

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `_names(text, name)`: the `(start, end)` of the occurrences of the local `name`, not members of that name.
fn names(text: &[char], name: &[char]) -> Vec<(usize, usize)> {
    let word = re(&format!(r"\b{}\b", escape(name).iter().collect::<String>()));
    let member = re(r"(?:->|\.)\s*$");
    finditer(&word, text, 0, text.len())
        .iter()
        .map(|m| span(m, 0))
        .filter(|&(s, _)| member.search(&text[..s], 0).is_none())
        .collect()
}

/// `_arm(clean, at, variable=None)`: `(variable, value, end)`.
fn arm(clean: &[char], at: usize, variable: Option<&[char]>) -> Option<(Text, Text, usize)> {
    let rx = re(&format!(r"\s*(?:\{{\s*)?(?P<v>{IDENT})\s*=(?!=)\s*(?P<x>[^;{{}}]+?)\s*;\s*(?:\}}\s*)?"));
    let m = rx.match_at(clean, at)?;
    let v = group(clean, &m, rx.names["v"]);
    if let Some(var) = variable {
        if v != var {
            return None;
        }
    }
    Some((v.to_vec(), strip(group(clean, &m, rx.names["x"])).to_vec(), span(&m, 0).1))
}

/// `_compare(clean, at, t)`: `(op, bound, end)`.
fn compare(clean: &[char], at: usize, t: &[char]) -> Option<(Text, Text, usize)> {
    let head = re(r"\s*if\s*\(").match_at(clean, at)?;
    let he = span(&head, 0).1;
    let stop = close_paren(clean, he - 1)?;
    let inside = slice(clean, he, stop - 1);
    let rx = full(&format!(r"\s*{}\s*(<=|>=|<|>)\s*({OPERAND})\s*", escape(t).iter().collect::<String>()));
    let f = rx.match_at(inside, 0)?;
    Some((group(inside, &f, 1).to_vec(), strip(group(inside, &f, 2)).to_vec(), stop))
}

fn operand(text: &[char]) -> Text {
    let t = strip(text);
    if full(OPERAND).match_at(t, 0).is_some() {
        return t.to_vec();
    }
    let mut out = vec!['('];
    out.extend_from_slice(t);
    out.push(')');
    out
}

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut result = vec![];
    let headrx = re(&format!(r"(?P<t>{IDENT})\s*=\s*(?P<expr>[^;{{}}=][^;{{}}]*?)\s*;\s*"));
    let bad_expr = re(&format!(r"{IDENT}\s*\(|\+\+|--|[^=!<>]=[^=]"));
    let call_like = re(&format!(r"{IDENT}\s*\(|\+\+|--"));
    let else_rx = re(r"\s*else\b");
    for head in finditer(&headrx, clean, part.opening + 1, part.end) {
        let t = group(clean, &head, headrx.names["t"]).to_vec();
        let expr = strip(group(clean, &head, headrx.names["expr"])).to_vec();
        if !names(&expr, &t).is_empty() || bad_expr.search(&expr, 0).is_some() {
            continue;
        }
        let hs = span(&head, 0);
        let Some(first) = compare(clean, hs.1, &t) else { continue };
        if first.0 != cs("<") && first.0 != cs("<=") {
            continue;
        }
        let Some(low) = arm(clean, first.2, None) else { continue };
        let v = low.0.clone();
        let Some(elsepart) = else_rx.match_at(clean, low.2) else { continue };
        let Some(second) = compare(clean, span(&elsepart, 0).1, &t) else { continue };
        if second.0 != cs(">") && second.0 != cs(">=") {
            continue;
        }
        let Some(high) = arm(clean, second.2, Some(&v)) else { continue };
        let Some(last) = else_rx.match_at(clean, high.2) else { continue };
        let Some(fin) = arm(clean, span(&last, 0).1, Some(&v)) else { continue };
        if fin.1 != t {
            continue;
        }
        let store_rx = re(&format!(r"\s*(?P<dst>[^;={{}}\n]+?)\s*=\s*{}\s*;", escape(&v).iter().collect::<String>()));
        let Some(store) = store_rx.match_at(clean, fin.2) else { continue };
        let dst = group(clean, &store, store_rx.names["dst"]);
        let dst_plain: Text = cs(&dst.iter().collect::<String>().replace("->", ""));
        if dst.windows(2).any(|w| w == ['=', '=']) || dst_plain.iter().any(|c| "<>!".contains(*c)) {
            continue;
        }
        if [&first.1, &second.1, &low.1, &high.1].iter().any(|x| call_like.search(x, 0).is_some()) {
            continue;
        }
        let store_end = span(&store, 0).1;
        let later = slice(clean, store_end, part.end);
        let assign = re(r"\s*=(?!=)");
        let mut skip = false;
        for nm in [&t, &v] {
            for (_, e) in names(later, nm) {
                if assign.match_at(slice_from(later, e), 0).is_none() {
                    skip = true;
                }
            }
        }
        if skip {
            continue;
        }
        let op = operand(&expr);
        let (lo, hi) = (operand(&low.1), operand(&high.1));
        let mut body = strip(dst).to_vec();
        let sp: Text = vec![' '];
        body = join(&[
            &body, &cs(" = "), &op, &sp, &first.0, &sp, &operand(&first.1), &cs(" ? "), &lo, &cs(" : "), &op, &sp, &second.0, &sp,
            &operand(&second.1), &cs(" ? "), &hi, &cs(" : "), &op, &cs(";"),
        ]);
        let edits: Vec<Edit> = vec![(hs.0, store_end, body)];
        result.push((cs(FAMILY), edit(source, &edits)));
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "clamp_chain_expression.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
