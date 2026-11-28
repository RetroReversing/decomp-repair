//! call_global_pointer_arg.py: a global word passed to a call, read through a pointer local to it.
//! Complete for every argument (no keep-Python domain).
use super::call_global_stage::plain_calls;
use super::integer_repair_support::{edit, view, IDENT, INTEGER};
use super::pattern_repairs::{re, slice, Edit};
use super::wave3_m_util::{fullmatch, grp, span};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "call_global_pointer_arg";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_words(source, header, body)`: `[(name, type)]` of the `extern` integer words not shadowed in the body.
fn words(source: &[char], header: &[char], body: &[char]) -> Vec<(Text, Text)> {
    let ext = re(&format!(r"\bextern\s+(?:const\s+)?(?P<type>{INTEGER})\s+(?P<name>{IDENT})\s*;"));
    let mut found: Vec<(Text, Text)> = vec![];
    for text in [header, source] {
        for hit in ext.find_all(text) {
            let t = grp(text, &hit, 1).unwrap();
            let parts: Vec<String> = st(t).split_whitespace().map(String::from).collect();
            let kind = cs(&parts.join(" "));
            let name = grp(text, &hit, 2).unwrap().to_vec();
            match found.iter_mut().find(|(n, _)| *n == name) {
                Some((_, v)) => *v = kind,
                None => found.push((name, kind)),
            }
        }
    }
    let shadow = re(&format!(r"\b(?:{INTEGER}|void|struct\s+{IDENT}|{IDENT})\s*\**\s+({IDENT})\s*(?=[;=,\[)])"));
    let shadowed: Vec<Text> = shadow.find_all(body).iter().map(|m| grp(body, m, 1).unwrap().to_vec()).collect();
    found.into_iter().filter(|(n, _)| !shadowed.contains(n)).collect()
}

type Hit = (usize, usize, Text, (usize, usize));

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let words = words(source, header, part.body());
    if words.is_empty() {
        return vec![];
    }
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    let taken: Vec<Text> = re(IDENT).find_all(&both).iter().map(|m| both[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let impure = re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|\b(?!(?:sizeof)\b){IDENT}\s*\("));
    let ident = cs(&format!(r"\s*({IDENT})\s*"));
    let mut calls: Vec<(usize, usize, Hit)> = vec![];
    for (start, end, _, spans) in plain_calls(&part, &[]) {
        let texts: Vec<&[char]> = spans.iter().map(|&(a, b)| slice(&part.clean, a, b)).collect();
        let mut hits: Vec<Hit> = vec![];
        for (&(a, b), t) in spans.iter().zip(&texts) {
            if let Some(m) = fullmatch(&[&ident], 0, t) {
                let w = grp(t, &m, 1).unwrap().to_vec();
                if words.iter().any(|(n, _)| *n == w) {
                    let (s, e) = span(&m, 1);
                    hits.push((a + s, a + e, w, (a, b)));
                }
            }
        }
        if hits.len() != 1 {
            continue;
        }
        let mut ptr = hits[0].2.clone();
        ptr.extend(cs("_ptr"));
        if taken.contains(&ptr) {
            continue;
        }
        if spans.iter().zip(&texts).any(|(sp, t)| *sp != hits[0].3 && impure.search(t, 0).is_some()) {
            continue;
        }
        let rest = slice(&part.clean, end + 1, part.clean.len());
        let Some(k) = rest.iter().position(|&c| c == ';') else { continue };
        calls.push((start, end + 1 + k + 1, hits.remove(0)));
    }
    calls.truncate(LIMIT);

    let make = |items: &[(usize, usize, Hit)]| -> Text {
        let mut changes: Vec<Edit> = vec![];
        for (start, stop, (a, b, word, _)) in items {
            let kind = words.iter().find(|(n, _)| n == word).unwrap().1.clone();
            let mut head = cs("{ const ");
            head.extend(kind);
            head.extend(cs(" *"));
            head.extend_from_slice(word);
            head.extend(cs("_ptr = &"));
            head.extend_from_slice(word);
            head.extend(cs("; "));
            changes.push((*start, *start, head));
            let mut deref = cs("*");
            deref.extend_from_slice(word);
            deref.extend(cs("_ptr"));
            changes.push((*a, *b, deref));
            changes.push((*stop, *stop, cs(" }")));
        }
        edit(source, &changes)
    };
    let mut children: Vec<(String, Text)> = calls.iter().map(|c| (FAMILY.to_string(), make(std::slice::from_ref(c)))).collect();
    if calls.len() > 1 {
        children.push((FAMILY.to_string(), make(&calls)));
    }
    children
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_global_pointer_arg.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
