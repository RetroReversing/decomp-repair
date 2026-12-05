//! call_result_argument_reuse.py: a call's result held in a local of its own, written back into the local that carried the
//! call's first argument.
use super::integer_repair_support::{edit, locals_for, refs, view, Decl};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "call_result_argument_reuse";
const LIMIT: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `re.sub(r'\s+', ' ', type)`.
fn kind(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut in_space = false;
    for &c in t {
        if py_isspace(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    // `_PLAIN.sub(r'\1', source)`: a `register` hint hides a declaration from the scalar scan
    let plain = re_m(&format!(r"^([ \t]*)register[ \t]+(?=(?:s|u)(?:8|16|32)[ \t]+{IDENT}[ \t]*;)"));
    let mut text: Text = vec![];
    let mut at = 0;
    for m in plain.find_all(source) {
        text.extend_from_slice(&source[at..m[0].unwrap()]);
        text.extend_from_slice(group(source, &m, 1));
        at = m[1].unwrap();
    }
    text.extend_from_slice(&source[at..]);
    let source: &[char] = &text;
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let decls: Vec<Decl> = locals_for(&part);
    let lookup = |n: &[char]| decls.iter().rev().find(|d| d.name(&part) == n);
    let call_re = re_m(&format!(r"^([ \t]*)({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*\([ \t]*({IDENT})[ \t]*([,)])"));
    let write = re(r"\s*(?:=(?!=)|\+\+|--|[-+*/%&|^]=|<<=|>>=)");
    let eq = re(r"\s*=(?!=)");
    let boundary = re(r"[;{}]\s*$");
    let blank_line = re(r"[ \t]*\n");
    let mut out = vec![];
    for call in finditer(&call_re, clean, part.opening + 1, part.end) {
        let (result, argument) = (group(clean, &call, 2), group(clean, &call, 4));
        let (rd, ad) = (lookup(result), lookup(argument));
        if result == argument || rd.is_none() || ad.is_none() || lookup(group(clean, &call, 3)).is_some() {
            continue;
        }
        let (rd, ad) = (rd.unwrap(), ad.unwrap());
        if kind(rd.type_(&part)) != kind(ad.type_(&part)) {
            continue;
        }
        let call_end = call[1].unwrap();
        let Some(end) = clean[call_end.min(clean.len())..].iter().position(|&c| c == ';').map(|p| p + call_end) else { continue };
        if slice(clean, call_end, end).contains(&'{') {
            continue;
        }
        let mentions = refs(&part, rd);
        let res_start = span(&call, 2).0;
        if mentions.is_empty() || mentions[0].0 != res_start || mentions[1..].iter().any(|m| write.match_at(clean, m.1).is_some()) {
            continue;
        }
        let arg_refs = refs(&part, ad);
        let before: Vec<&(usize, usize)> = arg_refs.iter().filter(|m| m.0 < res_start).collect();
        if let Some(first) = before.first() {
            let ok = eq.match_at(&clean[first.1..], 0).is_some() && boundary.search(&clean[..first.0], 0).is_some();
            if !ok {
                continue;
            }
        }
        if arg_refs.iter().any(|m| m.0 > end) || before.is_empty() {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = mentions.iter().map(|m| (m.0, m.1, argument.to_vec())).collect();
        let line = blank_line.match_at(&clean[rd.end.min(clean.len())..], 0).map(|m| m[1].unwrap());
        let start = clean[..rd.start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let whole = clean[start..rd.start].iter().all(|&c| py_isspace(c));
        let (a, b) = match (whole, line) {
            (true, Some(l)) => (start, rd.end + l),
            _ => (rd.start, rd.end),
        };
        edits.push((a, b, vec![]));
        out.push((FAMILY.to_string(), edit(source, &edits)));
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_result_argument_reuse.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&chars(f)), s(t)]))),
        _ => None,
    }
}
