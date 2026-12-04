//! loop_offset_copy_reuse.py: a count read several times by one statement before a loop, read there through a copy the
//! compiler keeps (the loop counter, or a byte offset stepped beside it). Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, re, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, lstrip, rstrip, sub};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILIES: [&str; 3] = ["loop_counter_copy_reuse", "loop_offset_copy_reuse", "loop_offset_copy_reuse_plain"];
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const WORD: &str = r"(?:s32|u32|int|signed\s+int|unsigned\s+int|unsigned)";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn j(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_fresh(clean, base)`.
fn fresh(clean: &[char], base: &str) -> String {
    let (mut name, mut n) = (base.to_string(), 2);
    while re(&format!(r"\b{name}\b")).search(clean, 0).is_some() {
        name = format!("{base}{n}");
        n += 1;
    }
    name
}

struct Loop {
    start: usize,
    end: usize,
    brace: usize,
    var: Text,
    bound: Text,
}

/// `_for_loops(clean, lo, hi)`.
fn for_loops(clean: &[char], lo: usize, hi: usize) -> Vec<Loop> {
    let mut out = vec![];
    let region = slice(clean, lo, hi);
    for m in re(&format!(r"\bfor\s*\(\s*({IDENT})\s*=\s*0\s*;")).find_all(region) {
        let ms = m[0].unwrap();
        let paren = lo + ms + region[ms..].iter().position(|&c| c == '(').unwrap();
        let Some(stop) = close(clean, paren, '(', ')') else { continue };
        let parts: Vec<&[char]> = slice(clean, paren + 1, stop.wrapping_sub(1)).split(|&c| c == ';').collect();
        let var = grp(region, &m, 1).unwrap().to_vec();
        if parts.len() != 3 {
            continue;
        }
        let v = e(&var);
        let bound = fullmatch(&[&cs(&format!(r"\s*{v}\s*<\s*([^;]+?)\s*"))], 0, parts[1]);
        let step = fullmatch(&[&cs(&format!(r"\s*(?:{v}\s*\+\+|\+\+\s*{v}|{v}\s*\+=\s*1)\s*"))], 0, parts[2]);
        let mut brace = stop;
        while brace < hi && crate::scan::py_isspace(clean[brace]) {
            brace += 1;
        }
        let (Some(bound), Some(_)) = (bound, step) else { continue };
        if brace >= hi || clean[brace] != '{' {
            continue;
        }
        let Some(end) = close(clean, brace, '{', '}') else { continue };
        out.push(Loop { start: lo + ms, end, brace, var, bound: grp(parts[1], &bound, 1).unwrap().to_vec() });
    }
    out
}

/// `_statement_before(clean, opening, loop_start, counter)`: `(start, end, var)`.
fn statement_before(clean: &[char], opening: usize, loop_start: usize, counter: &[char]) -> Vec<(usize, usize, Text)> {
    let mut found = vec![];
    let mut decls: Vec<Text> = vec![];
    let region = slice(clean, opening, loop_start);
    for m in re(&format!(r"(?:^|(?<=[;{{}}]))\s*{WORD}\s+({IDENT})\s*;")).find_all(region) {
        let v = grp(region, &m, 1).unwrap().to_vec();
        if !decls.contains(&v) {
            decls.push(v);
        }
    }
    let region = slice(clean, opening + 1, loop_start);
    for m in re(r"[^;{}]+;").find_all(region) {
        let text = &region[m[0].unwrap()..m[1].unwrap()];
        let start = opening + 1 + m[0].unwrap() + (text.len() - lstrip(text).len());
        for var in &decls {
            if var == counter {
                continue;
            }
            let v = e(var);
            let reads = re(&format!(r"(?<![\w.>]){v}\b")).find_all(text).len();
            if reads >= 3 && re(&format!(r"(?<![\w.>]){v}\s*(?:[-+*/%&|^]?=(?!=)|\+\+|--)")).search(text, 0).is_none() {
                found.push((start, opening + 1 + m[1].unwrap(), var.clone()));
            }
        }
    }
    found
}

/// `_replace_var(text, var, new)`.
fn replace_var(text: &[char], var: &[char], new: &[char]) -> Text {
    sub(&re(&format!(r"(?<![\w.>]){}\b", e(var))), new, text, 0)
}

/// `_indent(text, at)`.
fn indent(text: &[char], at: usize) -> Text {
    let line = text[..at.min(text.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    text[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

/// `_records(body, counter)`.
fn records(body: &[char], counter: &[char]) -> Vec<Text> {
    let mut found: Vec<Text> = vec![];
    let c = e(counter);
    let chain = re(&format!(r"({IDENT}(?:\s*(?:->|\.)\s*{IDENT})*)\s*\[\s*{c}\s*\]"));
    for m in chain.find_all(body) {
        let r = grp(body, &m, 1).unwrap();
        if re(&format!(r"\b{c}\b")).search(r, 0).is_some() || found.iter().any(|f| f == r) {
            continue;
        }
        found.push(r.to_vec());
    }
    found
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let mut results: Vec<(usize, Text)> = vec![];
    let float_re = re(&format!(r"\bextern\s+(?:f32|float)\s+({IDENT})\s*;"));
    let floats: BTreeSet<Text> = float_re.find_all(&clean).iter().map(|m| grp(&clean, m, 1).unwrap().to_vec()).collect();
    let escape_re = re(&format!(r"\b(?:goto|break|continue|return|switch)\b|(?:^|[;{{}}])\s*{IDENT}\s*:(?!:)"));
    for lp in for_loops(&clean, opening + 1, end.wrapping_sub(1)) {
        let (loop_start, loop_end, brace, counter, bound) = (lp.start, lp.end, lp.brace, &lp.var, &lp.bound);
        let body = slice(source, brace + 1, loop_end.wrapping_sub(1)).to_vec();
        let inner_clean = slice(&clean, brace + 1, loop_end.wrapping_sub(1));
        let cn = e(counter);
        if escape_re.search(inner_clean, 0).is_some() || re(&format!(r"\b{cn}\s*(?:[-+*/%&|^]?=(?!=)|\+\+|--)")).search(inner_clean, 0).is_some() {
            continue;
        }
        for (start, stop, var) in statement_before(&clean, opening, loop_start, counter) {
            if re(&format!(r"\b{cn}\b")).search(slice(&clean, start, loop_start), 0).is_some() {
                continue; // the counter is read between the statement and its loop
            }
            let ind = indent(source, start);
            let statement = slice(source, start, stop).to_vec();
            // 1: through the loop counter
            let text = j(&[
                slice(source, 0, start),
                counter,
                &cs(" = "),
                &var,
                &cs(";\n"),
                &ind,
                &replace_var(&statement, &var, counter),
                slice_from(source, stop),
            ]);
            results.push((0, text));
            let recs = records(inner_clean, counter);
            if recs.is_empty() {
                continue;
            }
            let offset = cs(&fresh(&clean, "off"));
            let inner: Text = if has_text(&body) {
                indent(source, brace + 1 + body.len() - lstrip(&body).len())
            } else {
                let mut i = ind.clone();
                i.extend_from_slice(&cs("    "));
                i
            };
            for record in &recs {
                let pat = e(record).replace("\\ ", "\\s*");
                let pattern = re(&format!(r"{pat}\s*\[\s*{cn}\s*\]\s*(\.)?"));
                let rs = st(record);
                let os = st(&offset);
                let mut new_body: Text = vec![];
                let mut last = 0;
                for m in pattern.find_all(&body) {
                    new_body.extend_from_slice(&body[last..m[0].unwrap()]);
                    let cast = format!("((__typeof__({rs}))({os} + (s32){rs}))");
                    new_body.extend_from_slice(&cs(&if m[2].is_some() { format!("{cast}->") } else { format!("(*{cast})") }));
                    last = m[1].unwrap();
                }
                new_body.extend_from_slice(&body[last..]);
                for hoist in [true, false] {
                    let used: Vec<&Text> = if hoist { floats.iter().filter(|f| re(&format!(r"\b{}\b", e(f))).search(&new_body, 0).is_some()).collect() } else { vec![] };
                    if hoist && used.is_empty() {
                        continue;
                    }
                    let (mut locals, mut head, mut loop_body): (Vec<String>, Text, Text) = (vec![], vec![], new_body.clone());
                    for (k, sym) in used.iter().enumerate() {
                        let local = fresh(&clean, &format!("k{k}"));
                        locals.push(format!("f32 {local};"));
                        head.extend_from_slice(&j(&[&ind, &cs(&format!("    {local} = ")), sym, &cs(";\n")]));
                        loop_body = sub(&re(&format!(r"\b{}\b", e(sym))), &cs(&local), &loop_body, 0);
                    }
                    let (is, bs, cs_) = (st(&ind), st(bound), st(counter));
                    let mut lp_text = cs(&format!("{cs_} = 0;\n{is}if ({cs_} < {bs}) {{\n"));
                    lp_text.extend_from_slice(&head);
                    lp_text.extend_from_slice(&cs(&format!("{is}    {os} = 0;\n{is}    do {{")));
                    lp_text.extend_from_slice(rstrip(&loop_body));
                    lp_text.extend_from_slice(&cs(&format!("\n{}{cs_}++;\n{}{os} += sizeof(*{rs});\n", st(&inner), st(&inner))));
                    lp_text.extend_from_slice(&cs(&format!("{is}    }} while ({cs_} < {bs});\n{is}}}")));
                    let mut text = j(&[
                        slice(source, 0, start),
                        &offset,
                        &cs(" = "),
                        &var,
                        &cs(";\n"),
                        &ind,
                        &replace_var(&statement, &var, &offset),
                        slice(source, stop, loop_start),
                        &lp_text,
                        slice_from(source, loop_end),
                    ]);
                    let mut all = vec![format!("s32 {os};")];
                    all.extend(locals);
                    let decls = all.join("\n    ");
                    text = j(&[slice(&text, 0, opening + 1), &cs(&format!("\n    {decls}")), slice_from(&text, opening + 1)]);
                    results.push((if hoist { 1 } else { 2 }, text));
                }
            }
        }
    }
    let mut unique: Vec<(String, Text)> = vec![];
    for (family, text) in results {
        if text != source && !unique.iter().any(|(_, t)| *t == text) {
            unique.push((FAMILIES[family].to_string(), text));
        }
    }
    unique.truncate(LIMIT);
    unique
}

/// `bool(body.strip())`.
fn has_text(body: &[char]) -> bool {
    body.iter().any(|&c| !crate::scan::py_isspace(c))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_offset_copy_reuse.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
