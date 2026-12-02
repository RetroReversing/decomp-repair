//! sqrtf_nan_fallback.py: m2c's inline square root with its NaN retry is the compiler's own `sqrtf`.
//! Complete for every argument of `variants(source, name, asm, header='')` and `evidence(asm)`. `asm` may be `none`.
use super::csource::{find, splitlines, strip as cstrip};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::brace_pairs_strict;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "sqrtf_nan_fallback";
const DOUBLE: &str = "sqrt_nan_fallback_double";
const MAX_ONE: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn gr<'a>(t: &'a [char], m: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    Some(&t[m[2 * n]?..m[2 * n + 1]?])
}

/// `void_parameter_return._rows(asm)`: `(op, args)` per instruction, `("label", "")` per label.
fn rows(asm: &[char]) -> Vec<(String, String)> {
    let label = re(r"^\s*(?:\.?[\w.$]+):\s*$");
    let line_re = re(r"^\s*(?:/\*.*?\*/)?\s*([a-z][\w.]*)\s*([^\n]*)$");
    let mut out = vec![];
    for line in splitlines(asm) {
        let s = cstrip(line);
        let starts = ["glabel", "endlabel", "."].iter().any(|p| s.starts_with(&cs(p)));
        if starts && s.last() != Some(&':') {
            continue;
        }
        if label.match_at(line, 0).is_some() && !s.starts_with(&cs("/*")) {
            out.push(("label".to_string(), String::new()));
            continue;
        }
        if let Some(hit) = line_re.match_at(line, 0) {
            let op = st(gr(line, &hit, 1).unwrap());
            if !op.ends_with(':') && !s.starts_with(&cs(".")) {
                out.push((op, st(cstrip(gr(line, &hit, 2).unwrap()))));
            }
        }
    }
    out
}

fn calls(rows: &[(String, String)]) -> BTreeSet<String> {
    rows.iter()
        .filter(|(op, args)| op == "jal" && !args.is_empty())
        .map(|(_, args)| args.split(|c: char| py_isspace(c)).find(|w| !w.is_empty()).unwrap_or("").to_string())
        .collect()
}

/// `evidence(asm)`: the functions the target calls, when it holds a `sqrt.s`; `None` when it holds none.
pub fn evidence(asm: &[char]) -> Option<BTreeSet<String>> {
    let r = rows(asm);
    if !r.iter().any(|(op, _)| op == "sqrt.s") {
        return None;
    }
    Some(calls(&r))
}

fn pairs_of(part: &View) -> Option<Vec<(usize, usize)>> {
    brace_pairs_strict(&part.clean, part.opening as isize, part.end as isize).flatten()
}

fn pair_close(pairs: &[(usize, usize)], open: usize) -> Option<usize> {
    pairs.iter().find(|p| p.0 == open).map(|p| p.1)
}

fn check_re() -> crate::pyre::Regex {
    re_m(&format!(r"^([ \t]*)if\s*\(\s*({IDENT})\s*!=\s*\2\s*\)\s*\{{"))
}

fn retry_match(t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(&format!(r"\s*(?:({IDENT})\s*=\s*)?({IDENT})\s*\([^;{{}}]*\)\s*;\s*"))], 0, t)
}

fn cut(source: &[char], spans: &[(usize, usize, Text)]) -> Vec<Edit> {
    spans
        .iter()
        .map(|(start, end, _)| {
            let mut tail = *end;
            while tail < source.len() && (source[tail] == ' ' || source[tail] == '\t') {
                tail += 1;
            }
            if tail < source.len() && source[tail] == '\n' {
                tail += 1;
            }
            (*start, tail, vec![])
        })
        .collect()
}

fn declared_re(source: &[char], header: &[char], pat: &str) -> bool {
    let mut all = source.to_vec();
    all.push('\n');
    all.extend_from_slice(header);
    re_m(pat).search(&all, 0).is_some()
}

fn line_start(source: &[char], before: usize) -> usize {
    source[..before.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

fn double(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let r = rows(asm);
    if !r.iter().any(|(op, _)| op == "sqrt.d") {
        return vec![];
    }
    let called = calls(&r);
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(pairs) = pairs_of(&part) else { return vec![] };
    let mut cuts: Vec<(usize, usize, Text)> = vec![];
    let mut roots: Vec<(usize, usize)> = vec![];
    for hit in finditer(&check_re(), clean, part.opening, part.end) {
        let Some(closing) = pair_close(&pairs, hit[1].unwrap() - 1) else { continue };
        let var = gr(clean, &hit, 2).unwrap().to_vec();
        let Some(retry) = retry_match(slice(clean, hit[1].unwrap(), closing)) else { continue };
        let inner = slice(clean, hit[1].unwrap(), closing);
        let callee = st(gr(inner, &retry, 2).unwrap());
        if !called.contains(&callee) {
            continue;
        }
        if let Some(set) = gr(inner, &retry, 1) {
            if set != &var[..] {
                continue;
            }
        }
        let spelled = if callee == "sqrt" { "sqrt".to_string() } else { format!("{}|sqrt", st(&escape(&cs(&callee)))) };
        let assigned = re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*", esc(&var))).find_all(slice(clean, part.opening, hit[0].unwrap()));
        let Some(lastm) = assigned.last() else { continue };
        let at = part.opening + lastm[1].unwrap();
        let Some(root) = re(&format!(r"(?:{spelled})(?=\s*\()")).match_at(clean, at) else { continue };
        let (rs, re_) = (root[0].unwrap(), root[1].unwrap());
        match roots.iter_mut().find(|r| r.0 == rs) {
            Some(r) => r.1 = re_,
            None => roots.push((rs, re_)),
        }
        cuts.push((hit[0].unwrap(), closing + 1, var));
    }
    if cuts.is_empty() {
        return vec![];
    }
    let have = declared_re(source, header, r"^[ \t]*(?:extern[ \t]+)?(?:f64|double)[ \t]+sqrt\s*\(");
    let mut edits = cut(source, &cuts);
    edits.extend(roots.iter().map(|&(a, b)| (a, b, cs("sqrt"))));
    if !have {
        let top = line_start(source, find(source, name).unwrap().0);
        edits.push((top, top, cs("double sqrt(double);\n")));
    }
    vec![(cs(DOUBLE), edit(source, &edits))]
}

fn live_root(asm: &[char]) -> bool {
    let r = rows(asm);
    let Some(last) = r.iter().rposition(|(op, _)| op == "sqrt.s") else { return false };
    let fv0 = re(r"\$(?:fv0|f0)\b");
    if fv0.match_at(&cs(&r[last].1), 0).is_none() {
        return false;
    }
    for (op, args) in &r[last + 1..] {
        if ["jal", "jalr", "jr", "nop", "label"].contains(&op.as_str()) || op.starts_with('b') || op.starts_with("c.") {
            continue;
        }
        if fv0.match_at(&cs(args), 0).is_some() {
            return false;
        }
    }
    true
}

fn sites(part: &View, called: &BTreeSet<String>) -> Vec<(usize, usize, Text)> {
    let clean = &part.clean;
    let Some(pairs) = pairs_of(part) else { return vec![] };
    let root = re(&format!(r"\b({IDENT})\s*=\s*sqrtf\s*\("));
    let mut found = vec![];
    for hit in finditer(&check_re(), clean, part.opening, part.end) {
        let opening = hit[1].unwrap() - 1;
        let Some(closing) = pair_close(&pairs, opening) else { continue };
        let inner = slice(clean, opening + 1, closing);
        let Some(retry) = retry_match(inner) else { continue };
        if !called.contains(&st(gr(inner, &retry, 2).unwrap())) {
            continue;
        }
        let var = gr(clean, &hit, 2).unwrap();
        let rooted = finditer(&root, clean, part.opening, hit[0].unwrap()).iter().any(|m| gr(clean, m, 1).unwrap() == var);
        if !rooted {
            continue;
        }
        if let Some(set) = gr(inner, &retry, 1) {
            let before = slice(clean, part.opening, hit[0].unwrap());
            if set != var && re(&format!(r"\b{}\s*=\s*{}\s*;", esc(set), esc(var))).search(before, 0).is_none() {
                continue;
            }
        }
        found.push((hit[0].unwrap(), closing + 1, var.to_vec()));
    }
    found
}

fn single(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(called) = evidence(asm) else { return vec![] };
    let Some(part) = view(source, name) else { return vec![] };
    let sites = sites(&part, &called);
    if sites.is_empty() {
        return vec![];
    }
    let top = line_start(source, find(source, name).unwrap().0);
    let proto: Vec<Edit> = if declared_re(source, header, r"^[ \t]*(?:extern[ \t]+)?(?:f32|float)[ \t]+sqrtf\s*\(") {
        vec![]
    } else {
        vec![(top, top, cs("f32 sqrtf(f32);\n"))]
    };
    let with = |mut e: Vec<Edit>| {
        e.extend(proto.clone());
        edit(source, &e)
    };
    let mut out = vec![(cs(FAMILY), with(cut(source, &sites)))];
    if sites.len() > 1 {
        for site in sites.iter().take(MAX_ONE) {
            out.push((cs(&format!("{FAMILY}_one")), with(cut(source, std::slice::from_ref(site)))));
        }
    }
    let last = sites.last().unwrap();
    let head_text = slice(&part.clean, top, part.opening);
    let sig = re(&format!(r"([^;{{}}]*?)\b{}\s*\([^()]*\)\s*$", esc(name))).search(head_text, 0);
    let tail = super::wave3_m_util::strip(slice(&part.clean, last.1, part.end));
    if let Some(sig) = sig {
        let head = &head_text[sig[2].unwrap()..sig[3].unwrap()];
        if tail == ['}'] && re(r"\bvoid\s*$").search(head, 0).is_some() && live_root(asm) {
            let at = top + sig[2].unwrap();
            let mut edits = cut(source, &sites);
            edits.extend(proto.clone());
            let void = (0..head.len()).rev().find(|&i| head[i..].starts_with(&cs("void"))).unwrap();
            edits.push((at + void, at + void + 4, cs("f32")));
            let close = part.clean[..part.end.min(part.clean.len())].iter().rposition(|&c| c == '}').unwrap();
            let mut ret = cs("    return ");
            ret.extend_from_slice(&last.2);
            ret.extend(cs(";\n"));
            edits.push((close, close, ret));
            out.push((cs(&format!("{FAMILY}_return")), edit(source, &edits)));
        }
    }
    out
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let mut out = single(source, name, asm, header);
    out.extend(double(source, name, asm, header));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let asm = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "sqrtf_nan_fallback.evidence" => Some(opt(evidence(&asm(a[0])), |set| list(&set.into_iter().collect::<Vec<_>>(), |x| s(&cs(x))))),
        "sqrtf_nan_fallback.variants" => {
            let header = a.get(3).map_or(vec![], |h| asm(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm(a[2]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
