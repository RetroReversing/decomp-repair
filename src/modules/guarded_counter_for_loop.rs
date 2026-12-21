//! guarded_counter_for_loop.py: a counted loop m2c wrote as a guarded `do { } while`, written as the `for` loop the game had.
//! Complete for every argument (`None` only when the volatile-step Rust twin hands one back).
use super::csource::{find_char, rfind_char, strip};
use super::identical_arm_collapse_repairs;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, slice_from, span};
use super::volatile_step_index;
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::HashMap;

type Text = Vec<char>;

const FAMILY: &str = "guarded_counter_for_loop";
const STEPPED: &str = "volatile_step_for_loop";
const MAX_COMBINED: usize = 6;

fn fm(p: &str, t: &[char]) -> Option<(Regex, Vec<Option<usize>>)> {
    let r = re(&format!(r"(?:{p})\Z"));
    let c = r.match_at(t, 0)?;
    Some((r, c))
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_plain(text)`: the comparable form of a count.
fn plain(text: &[char]) -> Text {
    let mut text = re(r"\s+").find_all(text).iter().rev().fold(text.to_vec(), |mut acc, m| {
        acc.drain(m[0].unwrap()..m[1].unwrap());
        acc
    });
    // `.replace('(s32)', '')`
    let pat = cs("(s32)");
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(&pat) { i += pat.len(); } else { out.push(text[i]); i += 1; }
    }
    text = out;
    let lone = re(&format!(r"\(({IDENT})\)"));
    loop {
        let before = text.clone();
        let mut next = vec![];
        let mut at = 0;
        for m in lone.find_all(&text) {
            next.extend_from_slice(&text[at..m[0].unwrap()]);
            next.extend_from_slice(group(&text, &m, 1));
            at = m[1].unwrap();
        }
        next.extend_from_slice(&text[at..]);
        text = next;
        if text.first() == Some(&'(') && close_paren(&text, 0) == Some(text.len()) {
            text = text[1..text.len() - 1].to_vec();
        }
        if text == before { return text; }
    }
}

fn helpers(clean: &[char]) -> HashMap<Text, (Text, Text)> {
    let r = re(&format!(
        r"(?:\binline\s+static|\bstatic\s+inline|\bstatic)\s+[\w\s*]+?\b(?P<name>{IDENT})\s*\(\s*(?:[\w\s*]+?[\s*])?(?P<param>{IDENT})\s*\)\s*\{{\s*return\s+(?P<body>[^;{{}}]+);\s*\}}"
    ));
    let (n, p, b) = (r.names["name"], r.names["param"], r.names["body"]);
    let mut out = HashMap::new();
    for m in r.find_all(clean) {
        out.insert(group(clean, &m, n).to_vec(), (group(clean, &m, p).to_vec(), group(clean, &m, b).to_vec()));
    }
    out
}

fn value(text: &[char], helpers: &HashMap<Text, (Text, Text)>) -> Text {
    let mut text = strip(text).to_vec();
    if let Some((r, call)) = fm(&format!(r"(?P<f>{IDENT})\s*\((?P<arg>[^(),]*(?:\([^()]*\)[^(),]*)*)\)"), &text) {
        let f = group(&text, &call, r.names["f"]).to_vec();
        if let Some((param, body)) = helpers.get(&f) {
            let arg = strip(group(&text, &call, r.names["arg"])).to_vec();
            let pr = re(&format!(r"(?<![\w.>]){}\b", esc(param)));
            let mut out = vec![];
            let mut at = 0;
            for m in pr.find_all(body) {
                out.extend_from_slice(&body[at..m[0].unwrap()]);
                out.push('(');
                out.extend_from_slice(&arg);
                out.push(')');
                at = m[1].unwrap();
            }
            out.extend_from_slice(&body[at..]);
            text = out;
        }
    }
    plain(&text)
}

/// The guard of a narrow unsigned bound: `x > 0` is drafted `x != 0` there, since the two are one branch (`beqz`). Only a
/// `u8`/`u16` read says so by itself; for any other count the `for` loop would skip a negative one the guard lets in.
/// Case: an N64 grid row walk (SN GCC 2.7.2 build 0006) whose width is a byte: 130 -> 0 as the `for` loop, where a `> 0`
/// guard on the same `do` loop stays at 130 (the test is loaded once more in the body unless loop.c rotates it).
fn unsigned_guard(condition: &[char]) -> Option<(Regex, Vec<Option<usize>>)> {
    fm(r"(?P<lhs>(?:M2C_FIELD\([^;{}]*,\s*u(?:8|16)\s*\*\s*,[^;{}()]*\)|\*\s*\(\s*u(?:8|16)\s*\*\s*\)[^;{}<>=!&|?]+))\s*!=\s*0", condition)
}

fn indent(source: &[char], at: usize) -> Text {
    let from = (rfind_char(source, '\n', at) + 1) as usize;
    source[from..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

fn loops(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let helpers = helpers(slice(clean, 0, part.opening));
    let if_re = re(r"\bif\s*\(");
    let mut out = vec![];
    for guard in finditer(&if_re, clean, part.opening + 1, part.end) {
        let (gs, ge) = span(&guard, 0);
        let Some(paren) = close_paren(clean, ge - 1) else { continue };
        let condition = slice(clean, ge, paren - 1);
        let Some((cr, count)) = fm(r"(?P<lhs>[\s\S]+?)\s*>\s*0", condition).or_else(|| unsigned_guard(condition)) else { continue };
        let Some(block) = re(r"\s*\{").match_at(slice_from(clean, paren), 0) else { continue };
        let open_at = paren + block[1].unwrap() - 1;
        let Some(shut) = close(clean, open_at, '{', '}') else { continue };
        let inside = slice(clean, open_at + 1, shut - 1);
        let Some(doo) = re(r"\s*do\s*\{").match_at(inside, 0) else { continue };
        let body_open = open_at + 1 + doo[1].unwrap() - 1;
        let Some(body_end) = close(clean, body_open, '{', '}') else { continue };
        let Some(tail) = re(r"\s*while\s*\(").match_at(slice(clean, body_end, shut - 1), 0) else { continue };
        let cond_open = body_end + tail[1].unwrap() - 1;
        let Some(cond_end) = close_paren(clean, cond_open) else { continue };
        if strip(slice(clean, cond_end, shut - 1)) != cs(";") { continue; }
        let cmp_text = slice(clean, cond_open + 1, cond_end - 1);
        let Some((kr, compare)) = fm(&format!(r"\s*(?P<c>{IDENT})\s*<\s*(?P<bound>[\s\S]+)"), cmp_text) else { continue };
        let counter = group(cmp_text, &compare, kr.names["c"]).to_vec();
        let bound = group(cmp_text, &compare, kr.names["bound"]).to_vec();
        if value(group(condition, &count, cr.names["lhs"]), &helpers) != plain(&bound) { continue; }
        let body = slice(clean, body_open + 1, body_end - 1);
        let step_pat = format!(
            r"(?P<head>[\s\S]*?)(?P<step>(?<![\w.>])(?:(?P<a>{IDENT})\s*\+=\s*1|(?P<b>{IDENT})\s*=\s*(?P=b)\s*\+\s*1|(?P<c>{IDENT})\+\+|\+\+(?P<d>{IDENT}))\s*;)\s*$"
        );
        let Some((sr, step)) = fm(&step_pat, body) else { continue };
        let stepped = ["a", "b", "c", "d"].iter().find_map(|k| {
            let g = sr.names[*k];
            step.get(2 * g).copied().flatten().map(|_| group(body, &step, g).to_vec())
        });
        if stepped.as_deref() != Some(&counter[..]) { continue; }
        let head = group(body, &step, sr.names["head"]);
        let c = esc(&counter);
        if re_m(r"\b(?:continue|goto|case|default)\b|^\s*\w+\s*:(?!:)").search(head, 0).is_some()
            || re(&format!(r"(?<![\w.>]){c}\s*(?:=(?!=)|[-+*/|&^%]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{c}\b|(?&)\s*{c}\b")).search(head, 0).is_some()
        {
            continue;
        }
        let before = slice(clean, part.opening + 1, gs);
        let starts = re(&format!(r"(?<![\w.>]){c}\s*=\s*0\s*;")).find_all(before);
        let Some(last) = starts.last() else { continue };
        let at = part.opening + 1 + last[0].unwrap();
        let stop = part.opening + 1 + last[1].unwrap();
        let between = slice(clean, stop, gs);
        if re(&format!(r"(?<![\w.>]){c}\b")).search(between, 0).is_some() { continue; }
        if re(&format!(r"\bfor\s*\([^)]*{c}")).search(between, 0).is_some() { continue; }
        let keep = slice(source, body_open + 1, body_open + 1 + head.len());
        let raw = slice(source, cond_open + 1, cond_end - 1);
        let lt = find_char(raw, '<', 0) as usize;
        let after = strip(&raw[lt + 1..]);
        let ind = indent(source, gs);
        let mut rep = cs("for (");
        for part_text in [&counter[..], &cs(" = 0; "), &counter, &cs(" < "), after, &cs("; "), &counter, &cs("++)\n"), &ind, &cs("{")] {
            rep.extend_from_slice(part_text);
        }
        let mut k = keep.to_vec();
        while k.last().is_some_and(|&ch| crate::scan::py_isspace(ch)) { k.pop(); }
        rep.extend(k);
        rep.push('\n');
        rep.extend_from_slice(&ind);
        rep.push('}');
        out.push(edit(source, &[(at, stop, vec![]), (gs, shut, rep)]));
    }
    out
}

fn chain(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut out: Vec<(String, Text)> = vec![];
    let mut starts: Vec<Text> = volatile_step_index::variants(source, name)?.into_iter().map(|(_, t)| t).collect();
    if starts.is_empty() { starts = vec![source.to_vec()]; }
    for start in starts {
        let mut collapsed: Vec<Text> = identical_arm_collapse_repairs::variants(&start, name, true).into_iter().map(|(_, t)| t).collect();
        if collapsed.is_empty() { collapsed = vec![start.clone()]; }
        for text in collapsed {
            for child in loops(&text, name) { out.push((STEPPED.to_string(), child)); }
        }
        if out.len() >= MAX_COMBINED { break; }
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for item in out { if !seen.contains(&item) { seen.push(item); } }
    seen.truncate(MAX_COMBINED);
    Some(seen)
}

/// `variants(source, name, header='')` (`only` unset). `None` when the volatile-step twin hands the chain back.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut out: Vec<(String, Text)> = loops(source, name).into_iter().map(|t| (FAMILY.to_string(), t)).collect();
    out.extend(chain(source, name)?);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_counter_for_loop.variants" => match variants(&text(a[0]), &text(a[1])) {
            Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".into()),
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guarded(kind: &str, test: &str) -> String {
        format!("void f(void *a) {{\n    s32 i;\n\n    i = 0;\n    if (M2C_FIELD(a, {kind} *, 0xF4) {test}) {{\n        do {{\n            g(a, i);\n            i += 1;\n        }} while (i < (s32) M2C_FIELD(a, {kind} *, 0xF4));\n    }}\n}}\n")
    }

    fn children(source: &str) -> Vec<String> {
        loops(&cs(source), &cs("f")).into_iter().map(|t| t.into_iter().collect()).collect()
    }

    #[test]
    fn an_unsigned_bound_guarded_by_not_zero_is_a_for_loop() {
        for kind in ["u8", "u16"] {
            let out = children(&guarded(kind, "!= 0"));
            assert_eq!(out.len(), 1);
            assert!(out[0].contains(&format!("for (i = 0; i < (s32) M2C_FIELD(a, {kind} *, 0xF4); i++)")), "{}", out[0]);
            assert!(!out[0].contains("do {") && !out[0].contains("!= 0"), "{}", out[0]);
        }
        assert_eq!(children(&guarded("s32", "> 0")).len(), 1);
    }

    #[test]
    fn a_signed_bound_guarded_by_not_zero_is_left_alone() {
        for kind in ["s8", "s16", "s32", "u32"] {
            assert!(children(&guarded(kind, "!= 0")).is_empty());
        }
    }
}
