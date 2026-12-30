//! wrapped_counter_repairs.py: a wrap-around counter tested before its step, as the game wrote it.
//! `None` (keep the Python): a constant with a leading zero (Python's `int(text, 0)` raises) or a function the second
//! lookup cannot find again.
use super::csource::{blank, find};
use super::pattern_repairs::close;
use super::wave3_m_util::{finditer, grp, int0, span};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};

const FAMILY: &str = "wrapped_counter_step";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|\d+";

type Text = Vec<char>;

fn re(p: &str, f: u32) -> Regex { rx(&[&cs(p)], f) }
fn st(t: &[char]) -> String { t.iter().collect() }

struct Hit { start: usize, end: usize, indent: Text, v: Text, op: char, cmp: Text, bound: Text, wrap: Text }

/// The test before the step that takes the branches the test after it took, as `(comparison, constant)`: `v + 1 >= B` is
/// `v >= B - 1`. `None` where the constant does not read.
fn before_step(h: &Hit) -> Option<(&'static str, Text)> {
    let cmp = st(&h.cmp);
    let (opposite, shift): (&'static str, i128) = match (h.op, cmp.as_str()) {
        ('+', ">=") => ("<", -1i128),
        ('+', ">") => ("<", 0),
        ('-', "<=") => (">", 1),
        ('-', "<") => (">", 0),
        _ => return None,
    };
    if shift == 0 {
        return Some((opposite, h.bound.clone()));
    }
    let value = int0(&h.bound).ok().flatten()? as i128 + shift;
    if value < 0 {
        return None;
    }
    let hex = h.bound.len() > 1 && matches!(h.bound[1], 'x' | 'X');
    Some((opposite, cs(&if hex { format!("0x{value:X}") } else { value.to_string() })))
}

/// `_declarations_end(clean, opening)`: where the function's first statement starts.
fn declarations_end(clean: &[char], opening: usize) -> usize {
    let blank_line = re(r"[ \t]*\n", 0);
    let decl = re(&format!(r"[ \t]*(?:(?:unsigned|signed|const|volatile|register|struct)\s+)*{IDENT}(?:\s+\**\s*|\s*\*+\s*){IDENT}\s*(?:\[[^]]*\])?\s*(?:=[^;]*)?;[ \t]*\n"), 0);
    let mut pos = opening + 1;
    loop {
        let m = blank_line.match_at(clean, pos).or_else(|| decl.match_at(clean, pos));
        match m {
            Some(m) if m[1].unwrap() != pos => pos = m[1].unwrap(),
            _ => return pos,
        }
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span_) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(o) = clean[span_.0..span_.1.min(clean.len())].iter().position(|&c| c == '{') else { return Some(vec![]) };
    let opening = span_.0 + o;
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    let step = re(&format!(
        r"^([ \t]*)({IDENT})\s*([-+])=\s*1\s*;[ \t]*\n[ \t]*if\s*\(\s*\2\s*(<=|>=|<|>)\s*({NUMBER})[uU]?\s*\)\s*\{{[ \t]*\n[ \t]*\2\s*=\s*({NUMBER})[uU]?\s*;[ \t]*\n[ \t]*\}}[ \t]*\n"), MULTILINE);
    let limit = &clean[..end.min(clean.len())];
    let mut hits: Vec<Hit> = vec![];
    let signed = |v: &str| {
        re(&format!(r"\b(?:s8|s16|s32|int|short|signed\s+char)\s+{v}\s*[;,)=]"), 0).search(&clean[span_.0..end], 0).is_some()
    };
    for m in finditer(&step, &clean, opening + 1, end) {
        let op = grp(limit, &m, 3).unwrap()[0];
        let cmp = grp(limit, &m, 4).unwrap().to_vec();
        let c = st(&cmp);
        // an unsigned counter stepped down past zero wraps to the top, which no test before the step shows
        let counter = st(grp(limit, &m, 2).unwrap());
        if (op == '-' && (c == "<=" || c == "<") && signed(&counter)) || (op == '+' && (c == ">=" || c == ">")) {
            let (a, b) = span(&m, 0);
            hits.push(Hit { start: a, end: b, indent: grp(limit, &m, 1).unwrap().to_vec(), v: grp(limit, &m, 2).unwrap().to_vec(), op, cmp,
                bound: grp(limit, &m, 5).unwrap().to_vec(), wrap: grp(limit, &m, 6).unwrap().to_vec() });
        }
    }
    hits.retain(|h| before_step(h).is_some());
    if hits.is_empty() { return Some(vec![]); }
    let mut text = source.to_vec();
    for h in hits.iter().rev() {
        let Some((opposite, bound)) = before_step(h) else { continue };
        let (ind, v) = (st(&h.indent), st(&h.v));
        let step_s = format!("{v} {}= 1;", h.op);
        let rewritten = format!("{ind}if ({v} {opposite} {}) {{\n{ind}    {step_s}\n{ind}}} else {{\n{ind}    {v} = {};\n{ind}}}\n", st(&bound), st(&h.wrap));
        let mut n = text[..h.start].to_vec();
        n.extend(cs(&rewritten));
        n.extend_from_slice(&text[h.end..]);
        text = n;
    }
    let mut result: Vec<(Text, Text)> = vec![(cs(FAMILY), text.clone())];
    let body = blank(&text);
    let span2 = find(&text, name)?;
    let open2 = span2.0 + body[span2.0..span2.1.min(body.len())].iter().position(|&c| c == '{')?;
    let end2 = close(&body, open2, '{', '}')?;
    let mut constants: Vec<Text> = vec![];
    for h in &hits {
        let bound = before_step(h).map_or_else(|| h.bound.clone(), |b| b.1);
        for x in [&bound, &h.wrap] { if !constants.contains(x) { constants.push(x.clone()); } }
    }
    for constant in constants {
        match int0(&constant) { Err(()) => return None, Ok(Some(v)) if v <= 1 => continue, _ => {} }
        let uses_re = re(&format!(r"(?<![\w.]){}(?![\w.])", st(&escape(&constant))), 0);
        let region = &body[open2..end2.min(body.len())];
        let uses = uses_re.find_all(region);
        if uses.len() < 2 { continue; }
        let mut local = text.clone();
        for m in uses.iter().rev() {
            let at = open2 + m[0].unwrap();
            let mut n = local[..at].to_vec();
            n.extend(cs("__repair_limit"));
            n.extend_from_slice(&local[(at + constant.len()).min(local.len())..]);
            local = n;
        }
        let decl_end = declarations_end(&blank(&local), open2);
        let mut n = local[..open2 + 1].to_vec();
        n.extend(cs("\n    s32 __repair_limit;"));
        n.extend_from_slice(&local[open2 + 1..decl_end.max(open2 + 1)]);
        n.extend(cs("    __repair_limit = "));
        n.extend_from_slice(&constant);
        n.extend(cs(";\n"));
        n.extend_from_slice(&local[decl_end.min(local.len())..]);
        result.push((cs(FAMILY), n));
    }
    result.truncate(3);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "wrapped_counter_repairs.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod audit14_tests {
    use super::*;

    #[test]
    fn the_test_before_the_step_wraps_at_the_same_value() {
        let src = "void f(void) {\n    s32 v;\n\n    v += 1;\n    if (v >= 11) {\n        v = 0;\n    }\n    v -= 1;\n    if (v < 0) {\n        v = 9;\n    }\n}\n";
        let out: String = variants(&cs(src), &cs("f")).unwrap()[0].1.iter().collect();
        assert!(out.contains("if (v < 10)") && out.contains("if (v > 0)"), "{out}");
        // Unsigned, a step below zero wraps to the top.
        let unsigned = "void f(void) {\n    u32 v;\n\n    v -= 1;\n    if (v < 1) {\n        v = 9;\n    }\n}\n";
        assert!(variants(&cs(unsigned), &cs("f")).unwrap().is_empty());
    }
}
