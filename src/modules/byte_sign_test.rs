//! byte_sign_test.py: a byte's (or halfword's) sign bit tested as `& 0x80` (`& 0x8000`), written as a signed value
//! compared with zero. `variants(source, name, arch)`; `arch` other than `mips` gives nothing.
use super::csource::find;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::{cs, escape, rx};

const FAMILY: &str = "byte_sign_test";
const HALFWORD: &str = "halfword_sign_test";
const UNSIGNED: &str = r"(?:u8|unsigned\s+char)";
const SIGNED: &str = r"(?:s8|signed\s+char)";

type Text = Vec<char>;

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn from_source(source: &[char], at: usize, ch: char) -> usize {
    (at..source.len()).find(|&i| source[i] == ch).expect("index")
}

/// `variants(source, name, arch='mips')`.
pub fn variants(source: &[char], name: &[char], arch: &[char]) -> Vec<(String, Text)> {
    if arch != cs("mips").as_slice() || find(source, name).is_none() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let mut out: Vec<(String, Text)> = vec![];
    let decl_re = re_m(&format!(r"^[ \t]*({UNSIGNED}|{SIGNED})[ \t]+([A-Za-z_]\w*)[ \t]*;"));
    let unsigned_re = re(UNSIGNED);
    let region = slice(&part.clean, part.opening, part.end);
    for declaration in finditer(&decl_re, region, 0, region.len()) {
        let local = group(region, &declaration, 2).to_vec();
        let body = slice(&part.clean, part.opening + 1, part.end - 1);
        let esc = escape(&local);
        let tests_re = rx(&[&cs(r"\bif\s*\(\s*(!?)\s*\(?\s*"), &esc, &cs(r"\s*&\s*(?:0x80|128)\s*\)?\s*\)")], 0);
        let tests = finditer(&tests_re, body, 0, body.len());
        let masks_re = rx(&[&cs(r"\b"), &esc, &cs(r"\s*&\s*(?:0x80|128)\b")], 0);
        let masks = finditer(&masks_re, body, 0, body.len()).len();
        if tests.is_empty() || masks != tests.len() {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        for test in &tests {
            let (ts, te) = span(test, 0);
            let at = part.opening + 1 + ts;
            let opening = from_source(source, at, '(');
            let closing = part.opening + 1 + te;
            let op = if group(body, test, 1).is_empty() { "<" } else { ">=" };
            edits.push((opening, closing, join(&[&cs("("), &local, &cs(" "), &cs(op), &cs(" 0)")])));
        }
        let kind = group(region, &declaration, 1);
        if unsigned_re.match_at(kind, 0).is_some() {
            let start = part.opening + span(&declaration, 1).0;
            edits.push((start, start + kind.len(), cs("s8")));
        }
        let child = edit(source, &edits);
        if child != source {
            out.push((FAMILY.to_string(), child));
        }
    }
    // A signed byte parameter tested the same way (`s8 arg1` ... `if (arg1 & 0x80)`): a 0x48-step angle wrap,
    // SN GCC 2.7.2 -O1, `bgez` on the shifted byte for `< 0` where `& 0x80` gave `andi` (400 -> 0).
    let head = slice(&part.clean, 0, part.opening);
    let params_re = re(&format!(r"[(,]\s*{SIGNED}\s+([A-Za-z_]\w*)\s*(?=[,)])"));
    let body = slice(&part.clean, part.opening + 1, part.end - 1);
    for param in finditer(&params_re, head, 0, head.len()) {
        let local = group(head, &param, 1).to_vec();
        let esc = escape(&local);
        let tests_re = rx(&[&cs(r"\bif\s*\(\s*(!?)\s*\(?\s*"), &esc, &cs(r"\s*&\s*(?:0x80|128)\s*\)?\s*\)")], 0);
        let tests = finditer(&tests_re, body, 0, body.len());
        let masks_re = rx(&[&cs(r"\b"), &esc, &cs(r"\s*&\s*(?:0x80|128)\b")], 0);
        if tests.is_empty() || finditer(&masks_re, body, 0, body.len()).len() != tests.len() {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        for test in &tests {
            let (ts, te) = span(test, 0);
            let at = part.opening + 1 + ts;
            let op = if group(body, test, 1).is_empty() { "<" } else { ">=" };
            edits.push((from_source(source, at, '('), part.opening + 1 + te, join(&[&cs("("), &local, &cs(" "), &cs(op), &cs(" 0)")])));
        }
        let child = edit(source, &edits);
        if child != source {
            out.push((FAMILY.to_string(), child));
        }
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for o in out {
        if !seen.contains(&o) {
            seen.push(o);
        }
    }
    seen.truncate(6);
    seen.extend(halfwords(source, &part));
    seen
}

/// `_halfwords`: each 16-bit local's `& 0x8000` conditions written as the signed halfword compared with zero.
fn halfwords(source: &[char], part: &View) -> Vec<(String, Text)> {
    let body = slice(&part.clean, part.opening + 1, part.end - 1);
    let decl = re_m(r"^[ \t]*(?:u16|s16|unsigned\s+short|short)[ \t]+([A-Za-z_]\w*)[ \t]*;");
    let mut locals: Vec<Text> = vec![];
    for m in finditer(&decl, body, 0, body.len()) {
        let l = group(body, &m, 1).to_vec();
        if !locals.contains(&l) {
            locals.push(l);
        }
    }
    let mut out = vec![];
    for local in locals {
        let tests_re = rx(&[&cs(r"\bif\s*\(\s*(!?)\s*\(?\s*"), &local, &cs(r"\s*&\s*(?:0x8000|32768)[uU]?\s*\)?\s*\)")], 0);
        let mut edits: Vec<Edit> = vec![];
        for test in finditer(&tests_re, body, 0, body.len()) {
            let (ts, te) = span(&test, 0);
            let at = part.opening + 1 + ts;
            let op = if group(body, &test, 1).is_empty() { "<" } else { ">=" };
            edits.push((from_source(source, at, '('), part.opening + 1 + te, join(&[&cs("((s16) "), &local, &cs(" "), &cs(op), &cs(" 0)")])));
        }
        if !edits.is_empty() {
            out.push((HALFWORD.to_string(), edit(source, &edits)));
        }
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_sign_test.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs("mips")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn signed_byte_parameter_sign_test() {
        let src = "void f(s16 i, s8 v) {\n    s8 w;\n    w = v;\n    if (v & 0x80) {\n        w = v + 0x48;\n    }\n    T[i] = w;\n}\n";
        let out = run(src);
        assert!(out.iter().any(|c| c.contains("if (v < 0) {")), "{out:?}");
    }

    #[test]
    fn unsigned_byte_parameter_left_alone() {
        assert!(run("void f(u8 v) {\n    if (v & 0x80) {\n        g();\n    }\n}\n").is_empty());
    }
}
