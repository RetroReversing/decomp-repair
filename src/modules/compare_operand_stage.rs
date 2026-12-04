//! compare_operand_stage.py: the right operand of a float comparison staged in a local (`d2 = a - b; if (d1 < d2)`).
use super::csource::rfind_char;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, span};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "compare_operand_stage";
const LIMIT: usize = 12;
const IDENT: &str = r"[A-Za-z_]\w*";
const FLOATS: &str = r"(?:f32|float|f64|double)";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn operand() -> String {
    format!(r"(?:{IDENT}(?:\s*(?:\.|->)\s*{IDENT})*|[0-9.]+f?)")
}

/// `identities(source)`: names of helpers that return their float argument unchanged (in the order Python's set iterates is
/// irrelevant: only membership is used).
pub fn identities(source: &[char]) -> Vec<Text> {
    let helper = re(&format!(
        r"(?:(?:inline|static)\s+)+(?:{FLOATS})\s+({IDENT})\s*\(\s*(?:{FLOATS})\s+({IDENT})\s*\)\s*{{\s*return\s+\2\s*;\s*}}"
    ));
    let mut out: Vec<Text> = vec![];
    for m in helper.find_all(source) {
        let n = group(source, &m, 1).to_vec();
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let flag = re(r"\b(?:volatile|asm|__asm__)\b");
    if flag.search(part.body(), 0).is_some() || super::pattern_repairs::contains(source, "__stage_cmp") {
        return vec![];
    }
    let clean = &part.clean;
    let decl = re(&format!(r"\b({FLOATS})\s+({IDENT})\s*;"));
    let region = &clean[part.opening..part.end.min(clean.len())];
    let kinds: Vec<(Text, Text)> = decl.find_all(region).iter().map(|m| (group(region, m, 2).to_vec(), group(region, m, 1).to_vec())).collect();
    let helpers = identities(source);
    let op = operand();
    let test = re(&format!(
        r"\bif\s*\(\s*(?P<left>{IDENT})\s*(?P<cmp><=|>=|<|>)\s*\(\s*(?P<a>{op})\s*(?P<op>[-+*])\s*(?P<b>{op}|{IDENT}\s*\(\s*{op}\s*\))\s*\)\s*\)"
    ));
    let call_re = re(&format!(r"({IDENT})\s*\(\s*({op})\s*\)\Z"));
    struct Site {
        start: usize,
        end: usize,
        left: Text,
        cmp: Text,
        kind: Text,
        expression: Text,
    }
    let mut sites: Vec<Site> = vec![];
    for hit in finditer(&test, clean, part.opening, part.end) {
        let left = group(clean, &hit, 1);
        let Some((_, kind)) = kinds.iter().rev().find(|(n, _)| n == left) else { continue };
        let mut right = group(clean, &hit, 5);
        if let Some(call) = call_re.match_at(right, 0) {
            if !helpers.iter().any(|h| h.as_slice() == group(right, &call, 1)) {
                continue;
            }
            right = group(right, &call, 2);
        }
        let mut expression = group(clean, &hit, 3).to_vec();
        expression.push(' ');
        expression.extend_from_slice(group(clean, &hit, 4));
        expression.push(' ');
        expression.extend_from_slice(right);
        let (start, end) = span(&hit, 0);
        sites.push(Site { start, end, left: left.to_vec(), cmp: group(clean, &hit, 2).to_vec(), kind: kind.clone(), expression });
    }
    if sites.is_empty() {
        return vec![];
    }
    let build = |chosen: &[&Site]| -> Text {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut used: Vec<Text> = vec![];
        for s in chosen {
            let mut local = chars("__stage_cmp_");
            local.extend_from_slice(&s.kind);
            if !used.contains(&s.kind) {
                used.push(s.kind.clone());
            }
            let line = (rfind_char(source, '\n', s.start) + 1) as usize;
            let before = &source[line.min(source.len())..s.start.min(source.len())];
            let indent: &[char] = if before.iter().all(|&c| py_isspace(c)) { before } else { &[] };
            let mut rep = local.clone();
            rep.extend(chars(" = "));
            rep.extend_from_slice(&s.expression);
            rep.extend(chars(";\n"));
            rep.extend_from_slice(indent);
            rep.extend(chars("if ("));
            rep.extend_from_slice(&s.left);
            rep.push(' ');
            rep.extend_from_slice(&s.cmp);
            rep.push(' ');
            rep.extend_from_slice(&local);
            rep.push(')');
            edits.push((s.start, s.end, rep));
        }
        let opening = part.opening + 1;
        let mut decls: Text = vec![];
        for k in &used {
            decls.extend(chars("\n  "));
            decls.extend_from_slice(k);
            decls.extend(chars(" __stage_cmp_"));
            decls.extend_from_slice(k);
            decls.push(';');
        }
        edits.push((opening, opening, decls));
        edit(source, &edits)
    };
    let mut out: Vec<Text> = vec![];
    for s in sites.iter().take(LIMIT) {
        out.push(build(&[s]));
    }
    if sites.len() > 1 {
        let all: Vec<&Site> = sites.iter().take(LIMIT).collect();
        out.push(build(&all));
    }
    let mut uniq: Vec<Text> = vec![];
    for t in out {
        if !uniq.contains(&t) {
            uniq.push(t);
        }
    }
    uniq.into_iter().map(|t| (FAMILY.to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_operand_stage.identities" => Some(list(&{ let mut v = identities(&text(a[0])); v.sort(); v }, |t| s(t))),
        "compare_operand_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&chars(f)), s(t)]))),
        _ => None,
    }
}
