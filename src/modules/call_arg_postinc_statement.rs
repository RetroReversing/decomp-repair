//! call_arg_postinc_statement.py: a counter post-incremented inside a call's argument, written with the increment as the
//! statement after the call.
use super::integer_repair_support::{address_taken, edit, view, View, IDENT, INTEGER};
use super::pattern_repairs::{close_paren, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{finditer, grp};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "call_arg_postinc_statement";
const LIMIT: usize = 8;
const KEYWORDS: [&str; 12] = ["if", "else", "for", "while", "do", "return", "switch", "case", "sizeof", "goto", "break", "continue"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_integer_locals(clean, part)`: integer locals and parameters.
fn integer_locals(clean: &[char], part: &View) -> BTreeSet<Text> {
    let head = slice(clean, 0, part.opening);
    let from = head.iter().rposition(|&c| c == '(').map_or(0, |i| i + 1);
    let params = &head[from..];
    let mut names = BTreeSet::new();
    let decl = re(&format!(r"(?:^|[;{{}},(])\s*(?:register\s+)?{INTEGER}\s+({IDENT})\s*(?=[;=,)])"));
    for text in [params, slice(clean, part.opening, part.end)] {
        for hit in decl.find_all(text) {
            names.insert(grp(text, &hit, 1).unwrap().to_vec());
        }
    }
    names
}

struct Site {
    start: usize,
    stop: usize,
    counter: Text,
    step: Text,
    end: usize,
    indent: Text,
}

/// `_calls(part)`: (dest, indent, callee start, the `(` of the argument list) for every statement that starts with a call.
fn calls(part: &View) -> Vec<(Option<Text>, Text, usize, usize)> {
    let clean = &part.clean;
    let mut out = vec![];
    let call = re_m(&format!(r"^([ \t]*)(?:({IDENT})\s*=\s*)?({IDENT})\s*\("));
    for m in finditer(&call, clean, part.opening + 1, part.end) {
        let callee = grp(clean, &m, 3).unwrap();
        if !KEYWORDS.iter().any(|k| cs(k) == callee) {
            out.push((grp(clean, &m, 2).map(|d| d.to_vec()), grp(clean, &m, 1).unwrap().to_vec(), m[6].unwrap(), m[1].unwrap() - 1));
        }
    }
    let indirect = re_m(&format!(r"^([ \t]*)(?:({IDENT})\s*=\s*)?(?=\()"));
    let paren = re(r"\s*\(");
    for m in finditer(&indirect, clean, part.opening + 1, part.end) {
        let after = close_paren(clean, m[1].unwrap()).filter(|&a| a != 0);
        if let Some(a) = after {
            if let Some(rest) = paren.match_at(clean, a) {
                out.push((grp(clean, &m, 2).map(|d| d.to_vec()), grp(clean, &m, 1).unwrap().to_vec(), m[1].unwrap(), rest[1].unwrap() - 1));
            }
        }
    }
    out
}

fn sites(part: &View) -> Vec<Site> {
    let clean = &part.clean;
    let integers = integer_locals(clean, part);
    let mut out = vec![];
    let semi = re(r"\s*;");
    let counter_re = re(&format!(r"(?<![\w.>])({IDENT})\s*(\+\+|--)"));
    for (dest, indent, callee_start, opening) in calls(part) {
        let Some(after) = close_paren(clean, opening).filter(|&a| a != 0) else { continue };
        if semi.match_at(slice(clean, after, part.end), 0).is_none() {
            continue;
        }
        let end = after + semi.match_at(slice_from(clean, after), 0).unwrap()[1].unwrap();
        let args = slice(clean, opening + 1, after - 1);
        let callee = slice(clean, callee_start, opening);
        for hit in counter_re.find_all(args) {
            let counter = grp(args, &hit, 1).unwrap().to_vec();
            if !integers.contains(&counter) || dest.as_ref() == Some(&counter) || address_taken(part.body(), &counter) {
                continue;
            }
            let mut joined = callee.to_vec();
            joined.push(' ');
            joined.extend_from_slice(args);
            if re(&format!(r"(?<![\w.]){}\b", st(&escape(&counter)))).find_all(&joined).len() != 1 {
                continue;
            }
            out.push(Site {
                start: opening + 1 + hit[0].unwrap(),
                stop: opening + 1 + hit[1].unwrap(),
                counter,
                step: grp(args, &hit, 2).unwrap().to_vec(),
                end,
                indent: indent.clone(),
            });
        }
    }
    out
}

fn child(source: &[char], chosen: &[&Site]) -> Text {
    let mut edits: Vec<Edit> = vec![];
    for s in chosen {
        edits.push((s.start, s.stop, s.counter.clone()));
        let mut ins = cs("\n");
        ins.extend_from_slice(&s.indent);
        ins.extend_from_slice(&s.counter);
        ins.extend_from_slice(&s.step);
        ins.push(';');
        edits.push((s.end, s.end, ins));
    }
    edit(source, &edits)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let all = sites(&part);
    let chosen: Vec<&Site> = all.iter().take(LIMIT).collect();
    let mut out: Vec<(String, Text)> = chosen.iter().map(|s| (FAMILY.to_string(), child(source, &[s]))).collect();
    if chosen.len() > 1 {
        out.push((FAMILY.to_string(), child(source, &chosen)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave7_i_util::answer;
    match name {
        "call_arg_postinc_statement.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
