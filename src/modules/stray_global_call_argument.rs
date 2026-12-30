//! stray_global_call_argument.py: a global m2c passed as a callee's trailing argument, taken out with the prototype.
//! `variants(source, name, header)`. `_arguments` is the Python loop (the typed kernel answers the same).
use super::csource::{strip, sub_with};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::close;
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const REPAIR_META: super::RustRepairMeta = super::RustRepairMeta {
    module: "stray_global_call_argument",
    families: &["stray_global_call_argument"],
    needs: &["source", "name", "header", "asm"],
    order: 50,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};
const FAMILY: &str = "stray_global_call_argument";
const IDENT: &str = r"[A-Za-z_]\w*";
const KEYWORDS: [&str; 7] = ["if", "while", "for", "switch", "return", "sizeof", "do"];

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// This module's own `_blank`: comments and strings to spaces, offsets kept.
fn blank(text: &[char]) -> Text {
    let r = rx(&[&cs(r#"/\*.*?\*/|//[^\n]*|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'"#)], DOTALL);
    sub_with(&r, text, |t, m| {
        t[m[0].unwrap()..m[1].unwrap()].iter().map(|&c| if c == '\n' { c } else { ' ' }).collect()
    })
}

fn arguments(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut spans, mut depth, mut begin) = (vec![], 0i32, start);
    for index in start..end {
        let c = clean[index];
        if "([{".contains(c) { depth += 1; }
        if ")]}".contains(c) { depth -= 1; }
        if c == ',' && depth == 0 {
            spans.push((begin, index));
            begin = index + 1;
        }
    }
    if !strip(sl(clean, begin, end)).is_empty() {
        spans.push((begin, end));
    }
    spans
}

fn globals(text: &[char]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let ex = re(r"(?m)^[ \t]*extern\b([^;(){}]*);");
    let ident = re(IDENT);
    for hit in ex.find_all(text) {
        let g = grp(text, &hit, 1).unwrap();
        let g = &g[..g.iter().position(|&c| c == '=').unwrap_or(g.len())];
        if g.contains(&'[') {
            continue;
        }
        if let Some(last) = ident.find_all(g).last() {
            names.insert(st(&g[last[0].unwrap()..last[1].unwrap()]));
        }
    }
    names
}

type Site = (usize, usize, Vec<(usize, usize)>);

fn prototype(clean: &[char], limit: usize, callee: &str) -> Option<Site> {
    let mut found = None;
    let r = re(&format!(r"(?m)^[^\n;{{}}()]*\b{}\s*\(", st(&escape(&cs(callee)))));
    let ws = re(r"\s*;");
    for hit in r.find_all(sl(clean, 0, limit)) {
        let he = hit[1].unwrap();
        let Some(end) = close(clean, he - 1, '(', ')') else { continue };
        if end == 0 || ws.match_at(sl(clean, end, clean.len()), 0).is_none() {
            continue;
        }
        found = Some((he, end - 1, arguments(clean, he, end - 1)));
    }
    found
}

fn declared(clean: &[char], callee: &str) -> bool {
    re(&format!(r"(?<![\w.>]){}\s*\(", st(&escape(&cs(callee))))).search(clean, 0).is_some()
}

/// What a trailing argument is judged by: the text of the call's last argument, seen from the function.
pub(super) struct Stray<'a> {
    pub callee: &'a str,
    pub value: &'a str,
    pub count: usize,
    /// The prototype's parameter list, comments blanked.
    pub parameters: &'a [char],
    pub body: &'a [char],
    pub parameter_names: &'a BTreeSet<String>,
    pub globals: &'a BTreeSet<String>,
    /// Whether the function declares `value` itself.
    pub local: bool,
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(String, Text)> {
    drop_trailing(source, name, header, FAMILY, |s| {
        // a register the listing fills for nothing but the call is an argument
        let passed = s.count <= 4 && super::call_arity_from_registers::written_before(asm, s.callee).iter().any(|w| w[s.count - 1] == Some(false));
        s.globals.contains(s.value) && !s.parameter_names.contains(s.value) && !s.local && !passed
    })
}

/// Every call of a callee whose last argument is one and the same value `stray` accepts, without it, the prototype too.
pub(super) fn drop_trailing(source: &[char], name: &[char], header: &[char], family: &str, stray_value: impl Fn(&Stray) -> bool) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let header_clean = blank(header);
    let mut globals_ = globals(sl(clean, 0, part.opening));
    globals_.extend(globals(&header_clean));
    let signature = sl(clean, 0, part.opening);
    let from = signature.iter().rposition(|&c| c == '(').map_or(0, |p| p + 1);
    let mut sig_tail = signature[from..].to_vec();
    sig_tail.push(')');
    let params: BTreeSet<String> = re(&format!(r"({IDENT})\s*(?:,|\)|\[)"))
        .find_all(&sig_tail)
        .iter()
        .map(|m| st(grp(&sig_tail, m, 1).unwrap()))
        .collect();
    let body = sl(clean, part.opening + 1, part.end);
    let mut calls: Vec<(String, Vec<Site>)> = vec![];
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    for hit in super::wave3_m_util::finditer(&call, clean, part.opening + 1, part.end) {
        let callee = st(grp(clean, &hit, 1).unwrap());
        if KEYWORDS.contains(&callee.as_str()) {
            continue;
        }
        let he = hit[1].unwrap();
        let Some(end) = close(clean, he - 1, '(', ')') else { continue };
        if end == 0 {
            continue;
        }
        let site = (he, end - 1, arguments(clean, he, end - 1));
        match calls.iter_mut().find(|(c, _)| *c == callee) {
            Some((_, v)) => v.push(site),
            None => calls.push((callee, vec![site])),
        }
    }
    let mut per_callee: Vec<Vec<(usize, usize, Text)>> = vec![];
    for (callee, sites) in &calls {
        let counts: BTreeSet<usize> = sites.iter().map(|s| s.2.len()).collect();
        if counts.len() != 1 || counts.contains(&0) || (!header_clean.is_empty() && declared(&header_clean, callee)) {
            continue;
        }
        let count = *counts.iter().next().unwrap();
        let Some(proto) = prototype(clean, part.opening, callee) else { continue };
        if proto.2.len() != count {
            continue;
        }
        let stray: BTreeSet<String> = sites.iter().map(|s| st(strip(sl(clean, s.2[count - 1].0, s.2[count - 1].1)))).collect();
        if stray.len() != 1 {
            continue;
        }
        let value = stray.into_iter().next().unwrap();
        if sites.iter().any(|s| s.2[..count - 1].iter().any(|&(a, b)| value == st(strip(sl(clean, a, b))))) {
            continue;
        }
        let vc = cs(&value);
        let shadow = re(&format!(r"(?m)^[ \t]*(?:{IDENT}[ \t*]+)+{}\s*(?:\[[^\]]*\])?\s*[;=,]", st(&escape(&vc))));
        let ps = &proto.2;
        if fullmatch(&[&cs(IDENT)], 0, &vc).is_none() {
            continue;
        }
        let facts = Stray {
            callee,
            value: &value,
            count,
            parameters: sl(clean, proto.0, proto.1),
            body,
            parameter_names: &params,
            globals: &globals_,
            local: shadow.search(body, 0).is_some(),
        };
        if !stray_value(&facts) {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for s in sites {
            let spans = &s.2;
            let begin = if count > 1 { spans[count - 2].1 } else { spans[count - 1].0 };
            edits.push((begin, spans[count - 1].1, vec![]));
        }
        let begin = if count > 1 { ps[count - 2].1 } else { ps[count - 1].0 };
        edits.push((begin, ps[count - 1].1, if count > 1 { vec![] } else { cs("void") }));
        per_callee.push(edits);
    }
    let mut out: Vec<(String, Text)> = per_callee.iter().map(|e| (family.to_string(), edit(source, e))).collect();
    if per_callee.len() > 1 {
        let all: Vec<_> = per_callee.iter().flatten().cloned().collect();
        out.push((family.to_string(), edit(source, &all)));
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for o in out {
        if !seen.contains(&o) {
            seen.push(o);
        }
    }
    seen
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stray_global_call_argument.variants" => {
            let header = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            let asm = if a.len() > 3 { text(a[3]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &header, &asm);
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_global_the_listing_loads_for_the_call_alone_stays_an_argument() {
        let source = cs("extern s32 D_1;\nvoid g(s32, s32);\nvoid f(void) {\n    g(1, D_1);\n}\n");
        let made = |asm: &str| variants(&source, &cs("f"), &[], &cs(asm)).len();
        assert_eq!(made("lw $a1, %lo(D_1)($at)\njal g\nli $a0, 1\n"), 0);
        assert_eq!(made("lw $a1, %lo(D_1)($at)\nsw $a1, 0($s0)\njal g\nli $a0, 1\n"), 1);
    }
}
