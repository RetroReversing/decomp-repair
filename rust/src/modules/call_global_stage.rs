//! call_global_stage.py: a global scalar passed to a call, read into a local on the line before the call.
//! Complete for every argument (no keep-Python domain).
use super::integer_repair_support::{edit, split_args, view, View, IDENT, INTEGER};
use super::pattern_repairs::{re, rstrip, slice, slice_from, Edit};
use super::wave3_m_util::{fullmatch, grp, span, strip};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "call_global_stage";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn not_a_call(c: &[char]) -> bool {
    ["if", "while", "for", "switch", "return", "sizeof", "else", "do"].iter().any(|k| c == &cs(k)[..])
}

/// `_words(source, header, clean_body)`: `[(name, type)]` of the `extern` integer words that are not shadowed in the function.
fn words(source: &[char], header: &[char], clean_body: &[char]) -> Vec<(Text, Text)> {
    let ext = re(&format!(r"\bextern\s+(?P<type>{INTEGER})\s+(?P<name>{IDENT})\s*;"));
    let mut found: Vec<(Text, Text)> = vec![];
    for text in [header, source] {
        for hit in ext.find_all(text) {
            let kind: Text = {
                let t = grp(text, &hit, 1).unwrap();
                let parts: Vec<String> = st(t).split_whitespace().map(String::from).collect();
                cs(&parts.join(" "))
            };
            let name = grp(text, &hit, 2).unwrap().to_vec();
            match found.iter_mut().find(|(n, _)| *n == name) {
                Some((_, v)) => *v = kind,
                None => found.push((name, kind)),
            }
        }
    }
    let shadow = re(&format!(r"\b(?:{INTEGER}|void|struct\s+{IDENT}|{IDENT})\s*\**\s+({IDENT})\s*(?=[;=,\[)])"));
    let shadowed: Vec<Text> = shadow.find_all(clean_body).iter().map(|m| grp(clean_body, m, 1).unwrap().to_vec()).collect();
    found.into_iter().filter(|(n, _)| !shadowed.contains(n)).collect()
}

/// `plain_calls(part, skip)`: `(statement start, closing paren, callee, [(arg start, arg end)])` of the plain call
/// statements of a function (`f(...);` directly in a block, never a name in `skip`).
pub fn plain_calls(part: &View, skip: &[Text]) -> Vec<(usize, usize, Text, Vec<(usize, usize)>)> {
    let clean = &part.clean;
    let mut found = vec![];
    let region = slice(clean, part.opening + 1, part.end.saturating_sub(1));
    for hit in re(&format!(r"(?<![\w.>])(?P<callee>{IDENT})\s*\(")).find_all(region) {
        let callee = grp(region, &hit, 1).unwrap().to_vec();
        let start = part.opening + 1 + hit[0].unwrap();
        let opening = part.opening + 1 + hit[1].unwrap() - 1;
        if not_a_call(&callee) || skip.contains(&callee) {
            continue;
        }
        let before = rstrip(slice(clean, 0, start));
        match before.last() {
            Some(c) if ";{}".contains(*c) => {}
            _ => continue,
        }
        let (mut depth, mut end) = (0i64, -1isize);
        for k in opening..part.end.min(clean.len()) {
            depth += (clean[k] == '(') as i64;
            depth -= (clean[k] == ')') as i64;
            if depth == 0 {
                end = k as isize;
                break;
            }
        }
        if end < 0 {
            continue;
        }
        let end = end as usize;
        if re(r"\s*;").match_at(slice_from(clean, end + 1), 0).is_none() {
            continue;
        }
        let args = split_args(slice(clean, opening + 1, end)).into_iter().map(|(a, b)| (opening + 1 + a, opening + 1 + b)).collect();
        found.push((start, end, callee, args));
    }
    found
}

type Staged = (usize, usize, Text);

fn statements(part: &View, words: &[(Text, Text)]) -> Vec<(usize, usize, Vec<Staged>, Text)> {
    let skip: Vec<Text> = words.iter().map(|(n, _)| n.clone()).collect();
    let impure = re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|\b(?!(?:sizeof)\b){IDENT}\s*\("));
    let ident = cs(&format!(r"\s*({IDENT})\s*"));
    let mut found = vec![];
    for (start, end, callee, spans) in plain_calls(part, &skip) {
        let mut staged = vec![];
        let mut others = vec![];
        for &(a, b) in &spans {
            let text = slice(&part.clean, a, b);
            let m = fullmatch(&[&ident], 0, text);
            match m {
                Some(m) if skip.contains(&grp(text, &m, 1).unwrap().to_vec()) => {
                    let (s, e) = span(&m, 1);
                    staged.push((a + s, a + e, text[s..e].to_vec()));
                }
                _ => others.push(text),
            }
        }
        if staged.is_empty() || others.iter().any(|o| impure.search(o, 0).is_some()) {
            continue;
        }
        found.push((start, end + 2, staged, callee));
    }
    found
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let words = words(source, header, part.body());
    if words.is_empty() {
        return vec![];
    }
    let mut calls = statements(&part, &words);
    calls.truncate(LIMIT);
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    let taken: Vec<Text> = re(IDENT).find_all(&both).iter().map(|m| both[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let kind_of = |w: &[char]| words.iter().find(|(n, _)| n == w).unwrap().1.clone();

    let edits = |items: &[(usize, usize, Vec<Staged>, Text)]| -> Option<Text> {
        let mut changes: Vec<Edit> = vec![];
        let mut declared: Vec<(Text, Text)> = vec![];
        for (start, _, staged, _) in items {
            let first = (0..(*start).min(source.len())).rev().find(|&i| source[i] == '\n').map_or(0, |p| p + 1);
            let alone = strip(slice(source, first, *start)).is_empty();
            let mut lines: Text = vec![];
            for (a, b, word) in staged {
                let mut fresh = word.clone();
                fresh.extend(cs("_stage"));
                if taken.contains(&fresh) {
                    return None;
                }
                let mut decl = cs("\n  ");
                decl.extend(kind_of(word));
                decl.push(' ');
                decl.extend_from_slice(&fresh);
                decl.push(';');
                match declared.iter_mut().find(|(k, _)| *k == fresh) {
                    Some((_, v)) => *v = decl,
                    None => declared.push((fresh.clone(), decl)),
                }
                if alone {
                    lines.extend_from_slice(slice(source, first, *start));
                }
                lines.extend_from_slice(&fresh);
                lines.extend(cs(" = "));
                lines.extend_from_slice(word);
                lines.push(';');
                lines.push(if alone { '\n' } else { ' ' });
                changes.push((*a, *b, fresh));
            }
            let at = if alone { first } else { *start };
            changes.push((at, at, lines));
        }
        changes.push((part.opening + 1, part.opening + 1, declared.into_iter().flat_map(|(_, v)| v).collect()));
        let text = edit(source, &changes);
        if text.is_empty() { None } else { Some(text) }
    };

    let mut children = vec![];
    for item in &calls {
        if let Some(t) = edits(std::slice::from_ref(item)) {
            children.push((FAMILY.to_string(), t));
        }
    }
    if calls.len() > 1 {
        if let Some(t) = edits(&calls) {
            children.push((FAMILY.to_string(), t));
        }
    }
    children
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_global_stage.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
