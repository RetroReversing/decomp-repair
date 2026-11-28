//! float_pun_depun.py: a float/integer pun union local becomes a plain `f32`. Complete (no keep-Python domain).
use super::csource::{blank, find};
use super::pattern_repairs::{close, re, re_m, slice, slice_from};
use super::wave3_m_util::{grp, span};
use super::cs;
use std::collections::BTreeMap;

type Text = Vec<char>;

const FAMILY: &str = "float_pun_depun";
const INTEGER: &str = r"(?:u32|s32|int|unsigned(?:\s+int)?)";
const MAX_MOVABLE: usize = 5;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn py_strip(t: &[char]) -> Text {
    let (mut a, mut b) = (0, t.len());
    while a < b && crate::scan::py_isspace(t[a]) { a += 1; }
    while b > a && crate::scan::py_isspace(t[b - 1]) { b -= 1; }
    t[a..b].to_vec()
}

/// `_puns(source)`: `[(typedef name, (float member, integer member))]` (dict order, later duplicates replace).
fn puns(source: &[char]) -> Vec<(String, (String, String))> {
    let union = re(r"typedef\s+union\s*\w*\s*\{([^{}]*)\}\s*(\w+)\s*;");
    let member = re(r"\b(f32|float|u32|s32|int|unsigned(?:\s+int)?)\s+(\w+)\s*;");
    let clean = blank(source);
    let mut found: Vec<(String, (String, String))> = vec![];
    for u in union.find_all(&clean) {
        let inner = grp(&clean, &u, 1).unwrap();
        let members: Vec<(String, String)> = member.find_all(inner).iter().map(|m| (st(grp(inner, m, 1).unwrap()), st(grp(inner, m, 2).unwrap()))).collect();
        let floats: Vec<&String> = members.iter().filter(|(t, _)| t == "f32" || t == "float").map(|(_, n)| n).collect();
        let ints: Vec<&String> = members.iter().filter(|(t, _)| !(t == "f32" || t == "float")).map(|(_, n)| n).collect();
        if members.len() == 2 && floats.len() == 1 && ints.len() == 1 {
            let name = st(grp(&clean, &u, 2).unwrap());
            let v = (floats[0].clone(), ints[0].clone());
            match found.iter_mut().find(|(k, _)| *k == name) {
                Some(e) => e.1 = v,
                None => found.push((name, v)),
            }
        }
    }
    found
}

fn is_word(c: char) -> bool {
    c == '_' || crate::scan::py_isalnum(c)
}

/// `_arrays(cbody, name, integer, skip)`: `None` when the pun is used any other way.
fn arrays(cbody: &[char], name: &str, integer: &str, skip: &[(usize, usize)]) -> Option<Vec<String>> {
    let uses = re(&format!(r"(?<![\w.>]){name}\b"));
    let flo = re(r"\.(\w+)\b");
    let eq = re(r"\s*=(?!=)");
    let any_word = re(r"\b\w+\b");
    let ptr = re(r"\(\s*\w+\s*\*\s*\)");
    let store_re = re(&format!(r"(\w+)\s*\[[^\]\n]+\]\s*=\s*{name}\.{integer}\s*;"));
    let mut found: Vec<String> = vec![];
    for u in uses.find_all(cbody) {
        let (ustart, uend) = (u[0].unwrap(), u[1].unwrap());
        if skip.iter().any(|&(a, b)| a <= ustart && ustart < b) {
            continue;
        }
        if let Some(m) = flo.match_at(cbody, uend) {
            if grp(cbody, &m, 1).unwrap() == &cs(integer)[..] {
                let window = slice(cbody, ustart.saturating_sub(80), uend + 3);
                let Some(s) = store_re.search(window, 0) else { return None };
                let a = st(grp(window, &s, 1).unwrap());
                if !found.contains(&a) {
                    found.push(a);
                }
            }
            continue;
        }
        let lead = slice(cbody, uend, uend + 3);
        if eq.match_at(lead, 0).is_some() {
            let semi = cbody.iter().skip(uend).position(|&c| c == ';').map(|p| p + uend);
            let stop = match semi {
                Some(s) => s,
                None => cbody.len().saturating_sub(1),
            };
            let rhs = slice(cbody, uend, stop);
            if ptr.search(rhs, 0).is_some() || any_word.search(rhs, 0).is_some() {
                continue;
            }
        }
        return None;
    }
    Some(found)
}

fn array_ok(cbody: &[char], array: &str) -> bool {
    let decl = re_m(&format!(r"^[ \t]*{INTEGER}[ \t]+{array}\s*\[\d+\]\s*;"));
    let Some(d) = decl.search(cbody, 0) else { return false };
    let (ds, de) = (d[0].unwrap(), d[1].unwrap());
    let total = re(&format!(r"(?<![\w.>]){array}\b")).find_all(cbody).iter().filter(|m| !(ds <= m[0].unwrap() && m[0].unwrap() < de)).count();
    let stores = re(&format!(r"(?<![\w.>]){array}\s*\[[^\]\n]+\]\s*=\s*\w+\.\w+\s*;")).find_all(cbody).len();
    total == stores
}

#[derive(Clone, PartialEq)]
struct Decl {
    start: usize,
    end: usize,
    indent: Text,
    kind: String,
    names: Vec<String>,
}

fn sub_with(re: &crate::pyre::Regex, t: &[char], f: impl Fn(&[char], &Vec<Option<usize>>) -> Text) -> Text {
    let mut out = vec![];
    let mut at = 0;
    for m in re.find_all(t) {
        out.extend_from_slice(&t[at..m[0].unwrap()]);
        out.extend(f(t, &m));
        at = m[1].unwrap();
    }
    out.extend_from_slice(&t[at..]);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let span_ = find(source, name);
    let puns = puns(source);
    let Some(span_) = span_ else { return vec![] };
    if puns.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let Some(opening) = (span_.0..span_.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let body = slice(source, opening, end);
    let cbody = slice(&clean, opening, end);
    let decl_re = re_m(r"^([ \t]*)(\w[\w ]*?)[ \t]+(\w+(?:[ \t]*,[ \t]*\w+)*)[ \t]*;[ \t]*\n");
    let decls: Vec<Decl> = decl_re.find_all(cbody).iter().map(|d| Decl {
        start: d[0].unwrap(),
        end: d[1].unwrap(),
        indent: grp(cbody, d, 1).unwrap().to_vec(),
        kind: st(&py_strip(grp(cbody, d, 2).unwrap())),
        names: grp(cbody, d, 3).unwrap().split(|&c| c == ',').map(|n| st(&py_strip(n))).collect(),
    }).collect();
    let pun_of = |k: &str| puns.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let groups: Vec<&Decl> = decls.iter().filter(|d| pun_of(&d.kind).is_some()).collect();
    if groups.is_empty() {
        return vec![];
    }
    let skip: Vec<(usize, usize)> = groups.iter().map(|d| (d.start, d.end)).collect();
    let mut done: Vec<(String, String)> = vec![];
    let mut arrs: Vec<String> = vec![];
    for g in &groups {
        for n in &g.names {
            let pun = pun_of(&g.kind).unwrap();
            if let Some(used) = arrays(cbody, n, &pun.1, &skip) {
                if used.iter().all(|a| array_ok(cbody, a)) {
                    match done.iter_mut().find(|(k, _)| k == n) {
                        Some(e) => e.1 = g.kind.clone(),
                        None => done.push((n.clone(), g.kind.clone())),
                    }
                    for a in used {
                        if !arrs.contains(&a) {
                            arrs.push(a);
                        }
                    }
                }
            }
        }
    }
    if done.is_empty() {
        return vec![];
    }
    let is_float = |k: &str| k == "f32" || k == "float";
    let first_start = groups[0].start;
    let movable: Vec<String> = decls.iter()
        .filter(|d| d.start > first_start && is_float(&d.kind) && !groups.iter().any(|g| **g == **d))
        .flat_map(|d| d.names.clone())
        .take(MAX_MOVABLE)
        .collect();
    let mut found: Vec<(String, Text)> = vec![];

    let build = |moved: &[String]| -> Text {
        let mut edits: BTreeMap<usize, (usize, String)> = BTreeMap::new();
        for g in &groups {
            let keep: Vec<&String> = g.names.iter().filter(|n| !done.iter().any(|(d, _)| d == *n)).collect();
            let indent = st(&g.indent);
            let mut new = String::new();
            if keep.len() != g.names.len() {
                let ds: Vec<&str> = g.names.iter().filter(|n| done.iter().any(|(d, _)| d == *n)).map(|s| s.as_str()).collect();
                new.push_str(&format!("{indent}f32 {};\n", ds.join(", ")));
            }
            if !keep.is_empty() {
                let ks: Vec<&str> = keep.iter().map(|s| s.as_str()).collect();
                new.push_str(&format!("{indent}{} {};\n", g.kind, ks.join(", ")));
            }
            edits.insert(g.start, (g.end, new));
        }
        if !moved.is_empty() {
            let (stop, new) = edits[&first_start].clone();
            edits.insert(first_start, (stop, format!("{}f32 {};\n{}", st(&groups[0].indent), moved.join(", "), new)));
            for d in &decls {
                if d.start > first_start && is_float(&d.kind) && !groups.iter().any(|g| **g == *d) && d.names.iter().any(|n| moved.contains(n)) {
                    let rest: Vec<&str> = d.names.iter().filter(|n| !moved.contains(n)).map(|s| s.as_str()).collect();
                    let text = if rest.is_empty() { String::new() } else { format!("{}f32 {};\n", st(&d.indent), rest.join(", ")) };
                    edits.insert(d.start, (d.end, text));
                }
            }
        }
        let mut out: Text = vec![];
        let mut cursor = 0;
        for (start, (stop, new)) in &edits {
            out.extend_from_slice(slice(body, cursor, *start));
            out.extend(cs(new));
            cursor = *stop;
        }
        out.extend_from_slice(slice_from(body, cursor));
        let mut text = out;
        for (n, kind) in &done {
            let pun = pun_of(kind).unwrap();
            text = sub_with(&re(&format!(r"(?<![\w.>]){n}\.(?:{}|{})\b", pun.0, pun.1)), &text, |_, _| cs(n));
        }
        for (kind, _) in &puns {
            text = sub_with(&re(&format!(r"\(\s*{kind}\s*\*\s*\)")), &text, |_, _| cs("(f32 *)"));
        }
        for array in &arrs {
            text = sub_with(&re_m(&format!(r"^([ \t]*){INTEGER}([ \t]+{array}\s*\[\d+\]\s*;)")), &text, |t, m| {
                let mut r = grp(t, m, 1).unwrap().to_vec();
                r.extend(cs("f32"));
                r.extend_from_slice(grp(t, m, 2).unwrap());
                r
            });
        }
        text
    };

    let mut candidates: Vec<Vec<String>> = vec![vec![]];
    let n = movable.len();
    for size in 1..=n {
        let mut idx: Vec<usize> = (0..size).collect();
        loop {
            candidates.push(idx.iter().map(|&i| movable[i].clone()).collect());
            let mut i = size;
            let mut advanced = false;
            while i > 0 {
                i -= 1;
                if idx[i] != i + n - size {
                    idx[i] += 1;
                    for j in i + 1..size {
                        idx[j] = idx[j - 1] + 1;
                    }
                    advanced = true;
                    break;
                }
            }
            if !advanced {
                break;
            }
        }
    }
    for moved in candidates {
        let mut candidate = slice(source, 0, opening).to_vec();
        candidate.extend(build(&moved));
        candidate.extend_from_slice(slice_from(source, end));
        let item = (FAMILY.to_string(), candidate);
        if item.1 != source && !found.contains(&item) {
            found.push(item);
        }
    }
    let _ = (is_word, span);
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_pun_depun.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
