//! command_post_increment.py: m2c's `cmd = list; list += 8;` through a byte pointer, written as a post-increment of a
//! two-word record.
use super::csource::{blank, find, find_char};
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;

type Text = Vec<char>;

const FAMILY: &str = "command_post_increment";
const RECORD: &str = "M2CCommandPair";
const TYPEDEF: &str = "typedef struct { unsigned int w0; unsigned int w1; } M2CCommandPair;\n";

fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = span.1.min(clean.len());
    let o = find_char(&clean[..hi], '{', span.0);
    if o < 0 {
        return vec![];
    }
    let opening = o as usize;
    let mut context: Text = clean[..span.0.min(clean.len())].to_vec();
    context.push('\n');
    context.extend(blank(header));
    let id = r"[A-Za-z_]\w*";
    let advance = rx(
        &[&cs(&format!(
            r"(?<![\w.>])({id})\s*=\s*({id})\s*;\s*(?:\2\s*\+=\s*(?:8|0x8)|\2\s*=\s*\1\s*\+\s*(?:8|0x8))\s*;"
        ))],
        0,
    );
    let ct = &clean[..hi];
    let mut hits = vec![];
    let (mut pos, mut adv) = (opening, false);
    while let Some(m) = advance.search_from(ct, pos, adv) {
        adv = m[0] == m[1];
        pos = m[1].unwrap();
        let p = g(ct, &m, 2);
        let bp = rx(
            &[&cs(r"(?:^|;|\})\s*(?:extern\s+)?(?:void|u8|s8|char|unsigned\s+char|signed\s+char)\s*\*\s*"), &escape(p), &cs(r"\s*;")],
            MULTILINE,
        );
        if bp.search(&context, 0).is_some() {
            hits.push(m);
        }
    }
    if hits.is_empty() {
        return vec![];
    }
    let mut child: Text = source.to_vec();
    for m in hits.iter().rev() {
        let (t, p) = (g(ct, m, 1), g(ct, m, 2));
        let mut rep: Text = t.to_vec();
        rep.extend(cs(&format!(" = (*({RECORD} **) &")));
        rep.extend_from_slice(p);
        rep.extend(cs(")++;"));
        let mut n: Text = child[..m[0].unwrap()].to_vec();
        n.extend(rep);
        n.extend_from_slice(&child[m[1].unwrap()..]);
        child = n;
    }
    if rx(&[&cs(&format!(r"\b{RECORD}\s*;"))], 0).search(&context, 0).is_none() {
        let mut n: Text = child[..span.0].to_vec();
        n.extend(cs(TYPEDEF));
        n.extend_from_slice(&child[span.0..]);
        child = n;
    }
    vec![(cs(FAMILY), child)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "command_post_increment.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
