//! sum_before_store_run.py: a sum of two loads stored last in a run of stores, computed into a local ahead of the run.
//! `variants` is complete for every argument the Python accepts.
use super::arm_block_support::{brace_pairs, statements};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{find_text, group, lstrip, re, rstrip, slice, slice_from, span};
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL};
use std::collections::BTreeSet;

const FAMILY: &str = "sum_before_store_run";
const RUN: usize = 3;
type Text = Vec<char>;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `_inner(clean, start, end)`: the statement inside any `do { } while (0);` wrappers.
fn inner(clean: &[char], start: usize, end: usize, open: &Regex, close: &Regex) -> (usize, usize) {
    let text = slice(clean, start, end);
    let lead = open.match_at(text, 0).unwrap()[1].unwrap();
    match close.search(text, lead) {
        Some(t) => (start + lead, start + t[0].unwrap()),
        None => (start + lead, end),
    }
}

/// `_split_sum(text)`: the two parts of a top-level ` + ` of `(A + B)`; `None` for anything else.
fn split_sum(text: &[char]) -> Option<(Text, Text)> {
    let text = strip(text);
    if !(text.first() == Some(&'(') && text.last() == Some(&')')) {
        return None;
    }
    let inner: &[char] = &text[1..text.len() - 1];
    let (mut depth, mut cut): (i64, Option<usize>) = (0, None);
    for (at, &c) in inner.iter().enumerate() {
        depth += "([".contains(c) as i64 - ")]".contains(c) as i64;
        if depth < 0 {
            // `(f32) (A + B)`: the first `(` closes before the last `)`, so these are not one pair of parentheses
            // around a sum (the candidate read `temp_sum = f32) (A + B;`).
            return None;
        }
        if depth == 0 && inner[at..].starts_with(&[' ', '+', ' ']) && cut.is_none() {
            cut = Some(at);
        } else if depth == 0 && "-*/<>?:|&".contains(c) && at > 0 && inner[at - 1] == ' ' {
            return None;
        }
    }
    let cut = cut?;
    Some((inner[..cut].to_vec(), inner[cut + 3..].to_vec()))
}

fn leading_blanks(t: &[char]) -> Text {
    t.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize) {
        Some(Some(p)) if !p.is_empty() => p,
        _ => return vec![],
    };
    let open = re(r"\A(?:do\s*\{\s*)*");
    let close = re(r"(?:\s*\}\s*while\s*\(\s*0\s*\)\s*;)*\Z");
    let store_rx = rx(&[&cs(&format!(r"\A(?P<lhs>M2C_FIELD\((?P<base>{IDENT}),[^;]*?\))\s*=\s*(?P<value>[^;]+?);\Z"))], DOTALL);
    let (g_base, g_value) = (store_rx.names["base"], store_rx.names["value"]);
    let cast_rx = re(r"\A\((?P<ty>[su](?:8|16|32))\)\s*");
    let g_ty = cast_rx.names["ty"];
    let call = re(r"\b(?!M2C_FIELD\b)[A-Za-z_]\w*\s*\(");
    let memory = re(r"M2C_FIELD\(|\*\s*[A-Za-z_(]");
    let mut fresh = cs("temp_sum");
    loop {
        let f: String = fresh.iter().collect();
        if re(&format!(r"\b{f}\b")).search(clean, 0).is_none() {
            break;
        }
        fresh.push('_');
    }
    let nl = find_text(clean, &['\n'], part.opening).map_or(0, |p| p + 1);
    let indent_head = {
        let b = leading_blanks(slice_from(source, nl));
        if b.is_empty() { cs("    ") } else { b }
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut sorted = pairs.clone();
    sorted.sort();
    for (block_open, block_close) in sorted {
        let Some(units) = statements(clean, block_open as isize + 1, block_close as isize) else { continue };
        for (index, &(start, end)) in units.iter().enumerate() {
            let (a, b) = inner(clean, start, end, &open, &close);
            let stmt = slice(clean, a, b);
            let Some(store) = store_rx.match_at(stmt, 0) else { continue };
            if stmt.contains(&'{') {
                continue;
            }
            let value_at = a + span(&store, g_value).0;
            let value = group(stmt, &store, g_value).to_vec();
            let cast = cast_rx.match_at(&value, 0);
            let cast_end = cast.as_ref().map_or(0, |c| c[1].unwrap());
            let body = value[cast_end..].to_vec();
            let Some((left, right)) = split_sum(&body) else { continue };
            if !(memory.search(&left, 0).is_some() && memory.search(&right, 0).is_some()) || call.search(&body, 0).is_some() {
                continue;
            }
            let body_at = value_at + cast_end;
            let mut bases: BTreeSet<Text> = BTreeSet::new();
            for back in 1..=RUN {
                if index < back {
                    break;
                }
                let (p, q) = inner(clean, units[index - back].0, units[index - back].1, &open, &close);
                let earlier_text = slice(clean, p, q);
                let Some(earlier) = store_rx.match_at(earlier_text, 0) else { break };
                if earlier_text.contains(&'{') || call.search(group(earlier_text, &earlier, g_value), 0).is_some() {
                    break;
                }
                bases.insert(group(earlier_text, &earlier, g_base).to_vec());
                if bases.iter().any(|base| {
                    let w: String = base.iter().collect();
                    re(&format!(r"\b{w}\b")).search(&body, 0).is_some()
                }) {
                    break;
                }
                let first = units[index - back].0;
                let ty: Text = match &cast {
                    Some(c) => {
                        let t = group(&value, c, g_ty);
                        if ["s32", "u32", "s16", "u16", "s8", "u8"].iter().any(|x| cs(x) == t) { t.to_vec() } else { cs("s32") }
                    }
                    None => cs("s32"),
                };
                let line = source[..first.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let indent = leading_blanks(slice_from(source, line));
                let stripped = strip(&body);
                let mut set_line = indent.clone();
                set_line.extend(&fresh);
                set_line.extend(cs(" = "));
                set_line.extend(slice(stripped, 1, stripped.len().saturating_sub(1)));
                set_line.extend(cs(";\n"));
                let mut decl = indent_head.clone();
                decl.extend(&ty);
                decl.push(' ');
                decl.extend(&fresh);
                decl.extend(cs(";\n"));
                let mut text = edit(source, &[(body_at, body_at + body.len(), fresh.clone()), (line, line, set_line), (nl, nl, decl)]);
                if let Some(c) = &cast {
                    let mut from = cs("= ");
                    from.extend(slice(&value, 0, c[1].unwrap()));
                    from.extend(&fresh);
                    from.push(';');
                    if let Some(at) = find_text(&text, &from, 0) {
                        let mut to = cs("= ");
                        to.extend(&fresh);
                        to.push(';');
                        let mut t2 = text[..at].to_vec();
                        t2.extend(to);
                        t2.extend_from_slice(&text[at + from.len()..]);
                        text = t2;
                    }
                }
                if !out.iter().any(|(_, t)| *t == text) {
                    out.push((cs(FAMILY), text));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sum_before_store_run.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cast_before_the_sum_is_not_its_parentheses() {
        // `(f32) (A + B)` lost its first and last character: `temp_sum = f32) (A + B;`
        assert_eq!(split_sum(&cs("(f32) (M2C_FIELD(a, f32 *, 4) + M2C_FIELD(b, f32 *, 4))")), None);
        assert_eq!(split_sum(&cs("(x + y)")), Some((cs("x"), cs("y"))));
        let source = cs("void f(void *a, void *b, void *r) {\n    M2C_FIELD(r, f32 *, 0) = (f32) (M2C_FIELD(a, f32 *, 0) + M2C_FIELD(b, f32 *, 0));\n    M2C_FIELD(r, f32 *, 4) = (f32) (M2C_FIELD(a, f32 *, 4) + M2C_FIELD(b, f32 *, 4));\n    M2C_FIELD(r, f32 *, 8) = (f32) (M2C_FIELD(a, f32 *, 8) + M2C_FIELD(b, f32 *, 8));\n}\n");
        assert!(variants(&source, &cs("f")).is_empty());
    }
}
