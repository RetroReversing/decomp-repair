//! formatter_repairs.py: bounded source-shape repairs observed in a large compiler-library formatter.
//! Complete for every argument (the Python never raises).
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, span};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const ID: &str = r"[A-Za-z_]\w*";

fn g(t: &[char]) -> String { t.iter().collect() }
fn strip(t: &[char]) -> &[char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && py_isspace(t[a]) { a += 1; }
    while b > a && py_isspace(t[b - 1]) { b -= 1; }
    &t[a..b]
}
fn rstrip_last(t: &[char]) -> Option<char> {
    let mut b = t.len();
    while b > 0 && py_isspace(t[b - 1]) { b -= 1; }
    if b == 0 { None } else { Some(t[b - 1]) }
}
fn depth_one(t: &[char]) -> bool {
    t.iter().filter(|&&c| c == '{').count() as isize - t.iter().filter(|&&c| c == '}').count() as isize == 1
}
fn splice3(source: &[char], a: usize, b: usize, mid: &[char]) -> Text {
    let mut o = source[..a].to_vec();
    o.extend_from_slice(mid);
    o.extend_from_slice(&source[b..]);
    o
}
fn push(out: &mut Vec<(Text, Text)>, family: &str, text: Text) { out.push((cs(family), text)); }

/// `variants(source, name, *, _bundles=True)`.
pub fn variants(source: &[char], name: &[char], bundles: bool) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[sp.0.min(clean.len())..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0) else { return vec![] };
    if clean[opening..sp.1].contains(&'#') || re(r"::|\b(?:class|template|namespace)\b").search(&clean, 0).is_some() { return vec![]; }
    let mut result: Vec<(Text, Text)> = vec![];
    let seg = slice(&clean, opening, sp.1);
    let mut declared: BTreeSet<Text> = BTreeSet::new();
    for m in re(&format!(r"\b(?:char|int|[su](?:8|16|32))\s+({ID})\s*;")).find_all(seg) {
        if depth_one(&seg[..m[0].unwrap()]) { declared.insert(group(seg, &m, 1).to_vec()); }
    }
    let cond = re(&format!(r"\b({ID})\s*=\s*(\*\s*{ID}\s*(?:\+\+)?);\s*if\s*\(\s*\1\s*(==|!=)"));
    for hit in cond.find_all(seg) {
        let h1 = group(seg, &hit, 1);
        if !declared.contains(h1) || re(&format!(r"\bvolatile\b[^;{{}}]*\b{}\b", g(&escape(h1)))).search(seg, 0).is_some() { continue; }
        let (a, b) = (opening + hit[0].unwrap(), opening + hit[1].unwrap());
        let mut r = cs("if ((");
        r.extend(h1);
        r.push('=');
        r.extend(group(seg, &hit, 2));
        r.push(')');
        r.extend(group(seg, &hit, 3));
        push(&mut result, "condition_assignment", splice3(source, a, b, &r));
    }
    let macro_re = re_m(&format!(r"^#define\s+({ID})\(([^)]+)\)\s+do\s*\{{\s*if\s*\(([^{{}};]+)\)\s*([^{{}};]+);\s*else\s+([^{{}};]+);\s*\}}\s*while\s*\(0\)\s*$"));
    let head = &source[..opening];
    for hit in macro_re.find_all(head) {
        let whole = slice(head, hit[0].unwrap(), hit[1].unwrap());
        if whole.contains(&'\\') || whole.windows(2).any(|w| w == ['#', '#']) { continue; }
        let h1 = group(head, &hit, 1);
        let uses = finditer(&re(&format!(r"\b{}\s*\(", g(&escape(h1)))), seg, 0, seg.len());
        if uses.is_empty() { continue; }
        let mut safe = true;
        for u in &uses {
            let at = opening + u[0].unwrap();
            let ending = close_paren(&clean, opening + u[1].unwrap() - 1);
            let ok = match ending {
                Some(e) => re(r"\s*;").match_at(&clean[e..], 0).is_some() && rstrip_last(&clean[opening..at]).map_or(true, |c| ";{}".contains(c)),
                None => false,
            };
            if !ok { safe = false; break; }
            let prefix = &clean[opening.max(at.saturating_sub(15))..at];
            if re(r"\b(?:return|sizeof)\s*$").search(prefix, 0).is_some() || re(r"[=+*/?:]\s*$").search(prefix, 0).is_some() { safe = false; break; }
        }
        if safe {
            let t = format!("#define {}({}) (({}) ? ({}) : ({}))", g(h1), g(group(head, &hit, 2)), g(group(head, &hit, 3)), g(group(head, &hit, 4)), g(group(head, &hit, 5)));
            push(&mut result, "conditional_output", splice3(source, hit[0].unwrap(), hit[1].unwrap(), &cs(&t)));
        }
    }
    let head_re = re(&format!(r"\s*({ID})\s*=\s*(\*\s*{ID}\+\+)\s*;\s*switch\s*\(\s*(\(\s*signed\s+char\s*\)\s*)?\1\s*\)\s*\{{"));
    for lp in re(r"\bfor\s*\(\s*;\s*;\s*\)\s*\{").find_all(seg) {
        let a = opening + lp[0].unwrap();
        let brace = opening + lp[1].unwrap() - 1;
        let Some(end) = close(&clean, brace, '{', '}') else { continue };
        let body = slice(&clean, brace + 1, end - 1);
        let Some(h) = head_re.match_at(body, 0) else { continue };
        if re(r"\b(?:for|while|do|goto)\b").search(body, 0).is_some() { continue; }
        let switch_brace = brace + 1 + h[1].unwrap() - 1;
        let Some(switch_end) = close(&clean, switch_brace, '{', '}') else { continue };
        let rest = cs(r"\s*break\s*;\s*");
        if fullmatch(&[&rest], 0, slice(&clean, switch_end, end - 1)).is_none() { continue; }
        let label = "decomp_flag_loop";
        if re(&format!(r"\b{label}\b")).search(&clean, 0).is_some() { continue; }
        let inner = slice(source, switch_brace + 1, switch_end - 1);
        if re(r"\bbreak\b").search(&blank(inner), 0).is_some() { continue; }
        let inner = sub(&re(r"\bcontinue\s*;"), inner, &cs(&format!("goto {label};")));
        let (h1, h2) = (g(group(body, &h, 1)), g(group(body, &h, 2)));
        let h3 = if h[6].is_some() { g(group(body, &h, 3)) } else { String::new() };
        let assignment = if !h3.is_empty() { format!("({h1}={h2})") } else { format!("{h1}={h2}") };
        let mut text = cs(&format!("{label}: switch ({h3}{assignment}) {{"));
        text.extend(inner);
        text.push('}');
        push(&mut result, "switch_flag_loop", splice3(source, a, end, &text));
    }
    let tail_re = re(&format!(r"\b({ID})\s*:\s*((?:{ID}\s*=\s*[^;{{}}]+;\s*){{1,4}}goto\s+{ID}\s*;)"));
    for tail in tail_re.find_all(seg) {
        let label = group(seg, &tail, 1);
        let jumps = finditer(&re(&format!(r"\bgoto\s+{}\s*;", g(&escape(label)))), seg, 0, seg.len());
        let (t2s, t2e) = span(&tail, 2);
        if !(1..=3).contains(&jumps.len()) || t2e - t2s > 300 { continue; }
        let block = &source[opening + t2s..opening + t2e];
        let mut edited = source.to_vec();
        for j in jumps.iter().rev() {
            let (a, b) = (opening + j[0].unwrap(), opening + j[1].unwrap());
            let mut mid = vec!['{'];
            mid.extend_from_slice(block);
            mid.push('}');
            edited = splice3(&edited, a, b, &mid);
        }
        push(&mut result, "shared_tail_copy", edited);
    }
    let body = slice(&clean, opening, sp.1);
    let mut scalar: BTreeSet<Text> = BTreeSet::new();
    let item_re = cs(&format!(r"\s*({ID})(?:\s*=\s*[01])?\s*"));
    let qual = re(r"\b(?:volatile|const)\b");
    for d in re(r"\b(?:int|[su](?:16|32))\s+([^;{}()]+);").find_all(body) {
        let s0 = d[0].unwrap();
        if !depth_one(&body[..s0]) { continue; }
        if qual.search(&body[s0.saturating_sub(12)..s0], 0).is_some() { continue; }
        for item in group(body, &d, 1).split(|&c| c == ',') {
            if let Some(m) = fullmatch(&[&item_re], 0, item) { scalar.insert(group(item, &m, 1).to_vec()); }
        }
    }
    let place = re(&format!(r"\b({ID})\s*=\s*(0|1);\s*((?:\*\s*{ID}\+\+\s*=\s*[^;{{}}]*;\s*){{1,2}})"));
    for hit in place.find_all(body) {
        let h1 = group(body, &hit, 1);
        let e1 = g(&escape(h1));
        if !scalar.contains(h1) || re(&format!(r"(?&)\s*{e1}\b")).search(body, 0).is_some() || re(&format!(r"\b{e1}\b")).search(group(body, &hit, 3), 0).is_some() { continue; }
        let (a, b) = (opening + hit[0].unwrap(), opening + hit[1].unwrap());
        let (s3, e3) = span(&hit, 3);
        let mut mid = source[opening + s3..opening + e3].to_vec();
        mid.extend(h1);
        mid.push('=');
        mid.extend(group(body, &hit, 2));
        mid.push(';');
        push(&mut result, "scalar_initialization_placement", splice3(source, a, b, &mid));
    }
    let three = re(&format!(r"\bint\s+({ID})\s*,\s*({ID})\s*,\s*({ID})(?=\s*[,;])"));
    for hit in three.find_all(body).into_iter().take(3) {
        let s0 = hit[0].unwrap();
        if !depth_one(&body[..s0]) { continue; }
        if qual.search(&body[s0.saturating_sub(12)..s0], 0).is_some() { continue; }
        let (a, b) = (opening + s0, opening + hit[1].unwrap());
        let names: Vec<&[char]> = (1..=3).map(|k| group(body, &hit, k)).collect();
        for order in [[1, 2, 0], [2, 0, 1], [1, 0, 2]] {
            let mut mid = cs("int ");
            for (k, i) in order.iter().enumerate() {
                if k > 0 { mid.extend(cs(", ")); }
                mid.extend(names[*i]);
            }
            push(&mut result, "scalar_declaration_order", splice3(source, a, b, &mid));
        }
    }
    let mut ordinary: BTreeSet<Text> = BTreeSet::new();
    for d in re(r"\bint\s+([^;{}()]+);").find_all(body) {
        let s0 = d[0].unwrap();
        if !depth_one(&body[..s0]) { continue; }
        if qual.search(&body[s0.saturating_sub(12)..s0], 0).is_some() { continue; }
        for item in group(body, &d, 1).split(|&c| c == ',') {
            if let Some(m) = fullmatch(&[&item_re], 0, item) { ordinary.insert(group(item, &m, 1).to_vec()); }
        }
    }
    for hit in re(&format!(r"\b({ID})\s*=\s*[01];\s*({ID})\s*=\s*[01];")).find_all(body) {
        let (h1, h2) = (group(body, &hit, 1), group(body, &hit, 2));
        if h1 == h2 || !ordinary.contains(h1) || !ordinary.contains(h2) { continue; }
        if [h1, h2].iter().any(|n| re(&format!(r"(?&)\s*{}\b", g(&escape(n)))).search(body, 0).is_some()) { continue; }
        let (a, b) = (opening + hit[0].unwrap(), opening + hit[1].unwrap());
        let t = &source[a..b];
        let semi = t.iter().position(|&c| c == ';').unwrap();
        let (first, second) = (&t[..semi], &t[semi + 1..]);
        let mut mid = strip(second).to_vec();
        mid.push(' ');
        mid.extend(first);
        mid.push(';');
        push(&mut result, "scalar_initialization_order", splice3(source, a, b, &mid));
    }
    let first: Vec<(Text, Text)> = result.clone();
    if bundles {
        for (family, candidate) in first.iter().take(6) {
            for (other, combined) in variants(candidate, name, false) {
                if other != *family && combined != source { result.push((cs("formatter_bundle"), combined)); break; }
            }
        }
        for (family, candidate) in &first {
            if *family != cs("scalar_declaration_order") { continue; }
            let single = candidate.clone();
            let mut candidate = candidate.clone();
            for wanted in ["scalar_initialization_placement", "scalar_initialization_order"] {
                let next = variants(&candidate, name, false).into_iter().find(|(f, _)| *f == cs(wanted)).map(|(_, s)| s);
                if let Some(n) = next { candidate = n; }
            }
            if candidate != single { result.insert(0, (cs("formatter_bundle"), candidate)); }
        }
    }
    let mut unique: Vec<(Text, Text)> = vec![];
    for r in result { if !unique.contains(&r) { unique.push(r); } }
    unique.truncate(32);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "formatter_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), true), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
