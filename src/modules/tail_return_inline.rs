//! tail_return_inline.py: m2c's result local at the exits, returned directly, and the last two-way exit the other way
//! round. Complete (no arguments are left to Python).
use super::csource::{blank, strip};
use super::escape;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close, group, negate, re, re_m, rstrip, slice, slice_from, Edit};

type Text = Vec<char>;

const FAMILY: &str = "return_local_inline";
const FLIPPED: &str = "return_local_inline_flip";
const ARMS: &str = "two_arm_result_return";
const TYPE: &str = r"(?:(?:unsigned|signed)\s+)?[A-Za-z_]\w*[\s*]+";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn cs(s: &str) -> Text {
    s.chars().collect()
}

fn ends_block(t: &[char]) -> bool {
    matches!(rstrip(t).last(), Some(';') | Some('{') | Some('}'))
}

/// `_locals(source, clean, name, opening, end)`.
fn locals(clean: &[char], name: &[char], opening: usize, end: usize) -> Vec<Text> {
    let header = re_m(&format!(r"^[ \t]*({TYPE}?){}\s*\(", esc(name))).search(slice(clean, 0, opening), 0);
    let Some(header) = header else { return vec![] };
    let ty = group(clean, &header, 1);
    let drop = re(r"\b(?:static|extern|inline)\b|\s");
    let mut returned: Text = vec![];
    let mut at = 0;
    for m in drop.find_all(ty) {
        returned.extend_from_slice(&ty[at..m[0].unwrap()]);
        at = m[1].unwrap();
    }
    returned.extend_from_slice(&ty[at..]);
    let region = slice(clean, opening, end);
    let mut found = vec![];
    let decl = re_m(&format!(r"^[ \t]*({TYPE})({IDENT})\s*;"));
    for hit in decl.find_all(region) {
        let v = group(region, &hit, 2).to_vec();
        let t: Text = group(region, &hit, 1).iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect();
        if t == returned && returned != cs("void") && re(&format!(r"(?&)\s*{}\b", esc(&v))).search(region, 0).is_none() {
            found.push(v);
        }
    }
    found
}

fn depth(t: &[char]) -> i64 {
    t.iter().filter(|&&c| c == '{').count() as i64 - t.iter().filter(|&&c| c == '}').count() as i64
}

/// `_unread_after(clean, opening, at, end, v)`.
fn unread_after(clean: &[char], opening: usize, at: usize, end: usize, v: &[char]) -> bool {
    if depth(slice(clean, opening, at)) != 1 || re(r"\bgoto\b").search(slice(clean, opening, end), 0).is_some() {
        return false;
    }
    let ve = esc(v);
    let Some(mention) = re(&format!(r"\b{ve}\b")).search(slice(clean, at, end), 0) else { return true };
    let start = at + mention[0].unwrap();
    let before = rstrip(&clean[..start]);
    depth(slice(clean, at, start)) == 0
        && matches!(before.last(), Some(';') | Some('{') | Some('}'))
        && re(&format!(r"{ve}\s*=(?!=)\s*(?:(?!\b{ve}\b)[^;])*;")).match_at(slice(clean, start, end), 0).is_some()
}

/// `_edits(source, clean, opening, end, v)`.
fn edits_for(source: &[char], clean: &[char], opening: usize, end: usize, v: &[char]) -> Vec<Edit> {
    let ve = esc(v);
    let mut edits: Vec<Edit> = vec![];
    let region = slice(clean, opening, end);
    let direct = re(&format!(r"(?<![\w.>])\b{ve}\s*=(?!=)\s*([^;{{}}]+);\s*return\s+{ve}\s*;"));
    for hit in direct.find_all(region) {
        let (start, stop) = (opening + hit[0].unwrap(), opening + hit[1].unwrap());
        if ends_block(&clean[..start]) {
            let e = strip(&source[opening + hit[2].unwrap()..opening + hit[3].unwrap()]);
            let mut text = cs("return ");
            text.extend_from_slice(e);
            text.push(';');
            edits.push((start, stop, text));
        }
    }
    let guarded = re(&format!(
        r"\b{ve}\s*=(?!=)\s*({IDENT})\s*;(\s*)if\s*\(([^{{}};]*)\)\s*\{{(\s*)return\s+({ve})\s*;"
    ));
    let ident = re(IDENT);
    for hit in guarded.find_all(region) {
        let start = opening + hit[0].unwrap();
        let hit_text = &region[hit[0].unwrap()..hit[1].unwrap()];
        let brace = start + hit_text.iter().position(|&c| c == '{').unwrap();
        let stop = close(clean, brace, '{', '}').filter(|&s| s != 0);
        let cond = group(region, &hit, 3);
        let names: Vec<Text> = ident.find_all(cond).iter().map(|m| cond[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let x = group(region, &hit, 1).to_vec();
        let Some(stop) = stop else { continue };
        if names.iter().any(|n| n == v) || names.contains(&x) || x == v {
            continue;
        }
        if !strip(slice(clean, opening + hit[1].unwrap(), stop - 1)).is_empty()
            || !ends_block(&clean[..start])
            || re(r"\s*else\b").match_at(slice(clean, stop, end), 0).is_some()
            || !unread_after(clean, opening, stop, end, v)
        {
            continue;
        }
        edits.push((start, opening + hit[4].unwrap() + (hit[5].unwrap() - hit[4].unwrap()), vec![]));
        edits.push((opening + hit[10].unwrap(), opening + hit[11].unwrap(), x));
    }
    edits
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut sorted = edits.to_vec();
    sorted.sort();
    sorted.reverse();
    let mut source = source.to_vec();
    for (start, stop, text) in sorted {
        let (a, b) = (start.min(source.len()), stop.min(source.len()));
        source = [&source[..a], &text[..], &source[b..]].concat();
    }
    source
}

/// `_flip(source, name)`.
fn flip(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = blank(source);
    let region = slice(&clean, 0, part.end);
    let pattern = re(r"\bif\s*\(([^{};]*)\)\s*\{\s*return\s+([^;{}]+);\s*\}\s*return\s+([^;{}]+);(?=\s*\}\s*$)");
    let all = pattern.find_all(region);
    let tail = all.last()?;
    if tail[0].unwrap() < part.opening || re(r"\belse\s*$").search(slice(&clean, 0, tail[0].unwrap()), 0).is_some() {
        return None;
    }
    let inverse = negate(&source[tail[2].unwrap()..tail[3].unwrap()]).filter(|i| !i.is_empty())?;
    let a = source[tail[4].unwrap()..tail[5].unwrap()].to_vec();
    let b = source[tail[6].unwrap()..tail[7].unwrap()].to_vec();
    Some(apply(source, &[(tail[2].unwrap(), tail[3].unwrap(), inverse), (tail[4].unwrap(), tail[5].unwrap(), b), (tail[6].unwrap(), tail[7].unwrap(), a)]))
}

/// `_two_arms(source, name)`.
fn two_arms(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let region = slice(&clean, 0, part.end);
    let pattern = re(&format!(
        r"\bif\s*\((?P<c>[^{{}};]*)\)\s*\{{\s*(?P<v>{IDENT})\s*=(?!=)\s*(?P<a>[^;{{}}]+);\s*\}}\s*else\s*\{{(?:\s*(?P<t>{IDENT})\s*=(?!=)\s*(?P<e>[^;{{}}]+);)?\s*(?P=v)\s*=(?!=)\s*(?P<b>[^;{{}}]+);\s*\}}\s*return\s+(?P=v)\s*;(?=\s*\}}\s*$)"
    ));
    let Some(tail) = pattern.search(region, 0) else { return vec![] };
    let tail_start = tail[0].unwrap();
    if tail_start < part.opening || !ends_block(&clean[..tail_start]) {
        return vec![];
    }
    let span = |k: usize| -> Option<(usize, usize)> { tail[2 * k].map(|s| (s, tail[2 * k + 1].unwrap())) };
    let v = group(region, &tail, 2).to_vec();
    let t = span(4).map(|(a, b)| region[a..b].to_vec());
    let found = locals(&clean, name, part.opening, part.end);
    if !found.contains(&v) || depth(slice(&clean, part.opening, tail_start)) != 1 {
        return vec![];
    }
    let text = |k: usize| -> Text {
        let (a, b) = span(k).unwrap();
        strip(&source[a..b]).to_vec()
    };
    let (c, a_text, b_text) = (text(1), text(3), text(6));
    let mut other = b_text.clone();
    if let Some(t) = &t {
        let (bs, be) = span(6).unwrap();
        let (es, ee) = span(5).unwrap();
        let te = esc(t);
        let uses = re(&format!(r"(?<![\w.>]){te}\b")).find_all(&region[bs..be]).len();
        if *t == v || !found.contains(t) || uses != 1 || re(&format!(r"\b{te}\b")).search(&region[es..ee], 0).is_some() {
            return vec![];
        }
        let value = strip(&source[es..ee]).to_vec();
        let mut with = vec!['('];
        with.extend_from_slice(&value);
        with.push(')');
        let mut out: Text = vec![];
        let mut at = 0;
        for m in re(&format!(r"(?<![\w.>]){te}\b")).find_all(&other) {
            out.extend_from_slice(&other[at..m[0].unwrap()]);
            out.extend_from_slice(&with);
            at = m[1].unwrap();
        }
        out.extend_from_slice(&other[at..]);
        other = out;
    }
    let mut joined = vec![];
    for k in [3, 6, 1] {
        let (s, e) = span(k).unwrap();
        joined.extend_from_slice(&region[s..e]);
    }
    if re(&format!(r"\b{}\b", esc(&v))).search(&joined, 0).is_some() {
        return vec![];
    }
    let inverse = negate(&c).unwrap_or_default();
    let mut out = vec![];
    for (test, first, second) in [(inverse, other.clone(), a_text.clone()), (c.clone(), a_text.clone(), other.clone())] {
        if !test.is_empty() {
            let mut replacement = cs("if (");
            replacement.extend_from_slice(&test);
            replacement.extend(cs(")\n    {\n        return "));
            replacement.extend_from_slice(&first);
            replacement.extend(cs(";\n    }\n    return "));
            replacement.extend_from_slice(&second);
            replacement.push(';');
            out.push((ARMS.to_string(), [&source[..tail_start], &replacement[..], slice_from(source, tail[1].unwrap())].concat()));
        }
    }
    out
}

fn inline(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let mut edits: Vec<Edit> = vec![];
    for v in locals(&clean, name, part.opening, part.end) {
        edits.extend(edits_for(source, &clean, part.opening, part.end, &v));
    }
    if edits.is_empty() {
        return vec![];
    }
    let inlined = apply(source, &edits);
    let flipped = flip(&inlined, name).filter(|f| !f.is_empty());
    let mut out = vec![];
    if let Some(f) = flipped {
        out.push((FLIPPED.to_string(), f));
    }
    out.push((FAMILY.to_string(), inlined));
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut out = two_arms(source, name);
    out.extend(inline(source, name));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "tail_return_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
