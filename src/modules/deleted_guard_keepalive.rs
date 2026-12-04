//! deleted_guard_keepalive.py: a loaded element stored from the two identical arms of a guard that names the loop's
//! pointers. Complete for every argument (no keep-Python domain).
use super::common_arm_tail_hoist;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice};
use super::wave3_m_util::{grp, rfind_ch};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "deleted_guard_keepalive";
const HOISTED: &str = "deleted_guard_keepalive_hoisted";
const LOCAL: &str = "t_gk";
const LIMIT: usize = 24;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn loops(clean: &[char], part: &View) -> Vec<(usize, usize)> {
    let mut spans = vec![];
    let region = slice(clean, part.opening, part.end);
    let body_re = re(r"\s*\{");
    for hit in re(r"\bdo\s*\{|\b(?:for|while)\s*\(").find_all(region) {
        let start = part.opening + hit[0].unwrap();
        let mut at = part.opening + hit[1].unwrap() - 1;
        if clean[at] == '(' {
            let Some(stop) = close_paren(clean, at) else { continue };
            let Some(body) = body_re.match_at(clean, stop) else { continue };
            at = body[1].unwrap() - 1;
        }
        if let Some(end) = close(clean, at, '{', '}') {
            spans.push((start, end));
        }
    }
    spans
}

fn stepped(text: &[char], name: &[char]) -> bool {
    let n = st(&escape(name));
    re(&format!(r"(?<![\w.>]){n}\s*(?:\+\+|--|[-+]=)|(?:\+\+|--)\s*{n}\b")).search(text, 0).is_some()
}

fn guarded(source: &[char], name: &[char]) -> Vec<(usize, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    if re(&format!(r"\b{LOCAL}\b")).search(clean, 0).is_some() {
        return vec![];
    }
    let pointer = re_m(&format!(
        r"^[ \t]*((?:(?:unsigned|signed|struct|union)\s+)*{IDENT})[ \t]*(\*+)[ \t]*({IDENT})\s*(?:;|=)"
    ));
    let mut pointers: Vec<(Text, (Text, usize))> = vec![];
    for m in finditer(&pointer, clean, part.opening + 1, part.end) {
        let nm = grp(clean, &m, 3).unwrap().to_vec();
        let ty: Vec<&[char]> = grp(clean, &m, 1).unwrap().split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
        let ty: Text = ty.join(&' ');
        let val = (ty, grp(clean, &m, 2).unwrap().len());
        if let Some(slot) = pointers.iter_mut().find(|(n, _)| *n == nm) {
            slot.1 = val;
        } else {
            pointers.push((nm, val));
        }
    }
    let lookup = |n: &[char]| pointers.iter().find(|(k, _)| k == n).map(|(_, v)| v);
    let spans = loops(clean, &part);
    let float = re(r"\b(?:float|double|f32|f64|volatile|void)\b");
    let store = re(&format!(r"\*\s*({IDENT})\s*=\s*(\*\s*(\*?\s*{IDENT}))\s*;"));
    let mut out = vec![];
    for hit in finditer(&store, clean, part.opening + 1, part.end) {
        let dest = grp(clean, &hit, 1).unwrap();
        let Some(info) = lookup(dest) else { continue };
        if info.1 != 1 || float.search(&info.0, 0).is_some() {
            continue;
        }
        let hs = hit[0].unwrap();
        let he = hit[1].unwrap();
        let before = &clean[..hs];
        let mut e = before.len();
        while e > 0 && py_isspace(before[e - 1]) {
            e -= 1;
        }
        if e == 0 || !matches!(before[e - 1], ';' | '{' | '}') {
            continue;
        }
        let around: Vec<&(usize, usize)> = spans.iter().filter(|s| s.0 < hs && hs < s.1).collect();
        let Some(best) = around.iter().min_by_key(|s| s.1 - s.0) else { continue };
        let lp = slice(clean, best.0, best.1);
        let loaded: Text = grp(clean, &hit, 3).unwrap().iter().copied().filter(|&c| !py_isspace(c)).collect();
        let trimmed: Text = loaded.iter().copied().skip_while(|&c| c == '*').collect();
        if trimmed == dest {
            continue;
        }
        let cursors: Vec<Text> = pointers.iter().filter(|(n, _)| n.as_slice() != dest && stepped(lp, n)).map(|(n, _)| n.clone()).collect();
        let mut guards: Vec<Vec<Text>> = vec![];
        if !cursors.is_empty() {
            let mut g = cursors.clone();
            g.push(loaded.clone());
            guards.push(g);
        }
        if cursors.len() > 1 {
            for n in &cursors {
                guards.push(vec![n.clone(), loaded.clone()]);
            }
        }
        guards.push(vec![loaded.clone()]);
        let line = rfind_ch(source, '\n', 0, hs).map_or(0, |p| p + 1);
        let mut indent: Text = source[line..hs].to_vec();
        if !indent.iter().all(|&c| py_isspace(c)) {
            indent = vec![];
        }
        let (rs, re_) = (hit[4].unwrap(), hit[5].unwrap());
        let value = &source[rs..re_];
        let mut arm = cs("*");
        arm.extend_from_slice(dest);
        arm.extend(cs(&format!(" = {LOCAL};")));
        let mut dtext = cs("\n    ");
        dtext.extend_from_slice(&info.0);
        dtext.extend(cs(&format!(" {LOCAL};")));
        let declaration = (part.opening + 1, part.opening + 1, dtext);
        for (rank, guard) in guards.iter().enumerate() {
            let mut uniq: Vec<&Text> = vec![];
            for g in guard {
                if !uniq.contains(&g) {
                    uniq.push(g);
                }
            }
            let mut terms = vec![];
            for (i, g) in uniq.iter().enumerate() {
                if i > 0 {
                    terms.extend(cs(" && "));
                }
                terms.extend_from_slice(g);
            }
            let mut t = cs(&format!("{LOCAL} = "));
            t.extend_from_slice(value);
            t.extend(cs(";\n"));
            t.extend_from_slice(&indent);
            t.extend(cs("if ("));
            t.extend(terms);
            t.extend(cs(") { "));
            t.extend_from_slice(&arm);
            t.extend(cs(" } else { "));
            t.extend_from_slice(&arm);
            t.extend(cs(" }"));
            out.push((rank, edit(source, &[declaration.clone(), (hs, he, t)])));
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut found: Vec<(usize, u8, &str, Text)> = vec![];
    for (family, text) in common_arm_tail_hoist::variants(source, name) {
        if family == "common_arm_tail_hoist" {
            for (rank, child) in guarded(&text, name) {
                found.push((rank, 0, HOISTED, child));
            }
        }
    }
    for (rank, child) in guarded(source, name) {
        found.push((rank, 1, FAMILY, child));
    }
    found.sort_by_key(|f| (f.0, f.1));
    let mut result: Vec<(String, Text)> = vec![];
    for (_, _, family, child) in found {
        if !result.iter().any(|(_, t)| *t == child) {
            result.push((family.to_string(), child));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "deleted_guard_keepalive.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
