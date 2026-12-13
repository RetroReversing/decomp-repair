//! local_width_group.py: word locals that copy each other, narrowed together to the cast they all carry.
use super::q_util::*;
use super::{cs, rx};
use crate::scan::py_isspace;

const FAMILY: &str = "local_width_group";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const NARROW: &str = r"(?:s8|u8|char|signed\s+char|unsigned\s+char|s16|u16|short|unsigned\s+short)";

fn collapse(c: &[char]) -> Text {
    let mut out = vec![];
    let mut in_space = false;
    for &ch in c {
        if py_isspace(ch) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(ch);
            in_space = false;
        }
    }
    out
}

fn groups(members: &[Text], edges: &[(Text, Text)]) -> Vec<Vec<Text>> {
    let mut seen: Vec<Text> = vec![];
    let mut out = vec![];
    for start in members {
        if seen.contains(start) {
            continue;
        }
        let mut stack = vec![start.clone()];
        let mut group: Vec<Text> = vec![];
        while let Some(node) = stack.pop() {
            if seen.contains(&node) {
                continue;
            }
            seen.push(node.clone());
            group.push(node.clone());
            for (a, b) in edges {
                if *a == node {
                    stack.push(b.clone());
                }
            }
            for (a, b) in edges {
                if *b == node {
                    stack.push(a.clone());
                }
            }
        }
        if group.len() > 1 {
            group.sort_by_key(|g| members.iter().position(|m| m == g).unwrap());
            out.push(group);
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = super::csource::find(source, name) else { return vec![] };
    let clean = super::csource::blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    if clean[opening..span.1].contains(&'#') || rx(&[&cs(r"\bvolatile\b")], 0).search(&clean, 0).is_some() {
        return vec![];
    }
    let body = &clean[opening..span.1];
    let decl = rx(&[&cs(&format!(r"(?:^|(?<=[;{{}}]))\s*(?P<type>s32|u32|int|unsigned\s+int)\s+(?P<name>{IDENT})\s*;"))], 0);
    let (ti, ni) = (gi(&decl, "type"), gi(&decl, "name"));
    let mut members: Vec<Text> = vec![];
    let mut casts: Vec<(Text, Vec<Text>)> = vec![];
    let mut where_: Vec<(Text, (usize, usize))> = vec![];
    for hit in decl.find_all(body) {
        let var = grp(body, &hit, ni).unwrap().to_vec();
        let vs: String = var.iter().collect();
        if rx(&[&cs(&format!(r"(?&)\s*{vs}\b"))], 0).search(body, 0).is_some() {
            continue;
        }
        let dup = rx(&[&cs(&format!(r"\b(?:s32|u32|int|unsigned\s+int|char|short|[su](?:8|16))\s+{vs}\s*[;=,]"))], 0);
        if dup.find_all(body).len() != 1 {
            continue;
        }
        let cast = rx(&[&cs(&format!(r"\(\s*({NARROW})\s*\)\s*{vs}\b"))], 0);
        let rest = &body[hit[1].unwrap()..];
        let found: Vec<Text> = cast.find_all(rest).iter().map(|m| collapse(grp(rest, m, 1).unwrap())).collect();
        if found.is_empty() {
            continue;
        }
        members.push(var.clone());
        casts.push((var.clone(), found));
        where_.push((var, (opening + hit[2 * ti].unwrap(), opening + hit[2 * ti + 1].unwrap())));
    }
    let edge_re = rx(&[&cs(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*({IDENT})\s*;"))], 0);
    let has = |v: &Text| where_.iter().any(|(k, _)| k == v);
    let edges: Vec<(Text, Text)> = edge_re
        .find_all(body)
        .iter()
        .map(|m| (grp(body, m, 1).unwrap().to_vec(), grp(body, m, 2).unwrap().to_vec()))
        .filter(|(a, b)| has(a) && has(b) && a != b)
        .collect();
    let cast_of = |v: &Text| -> &Vec<Text> { &casts.iter().find(|(k, _)| k == v).unwrap().1 };
    let where_of = |v: &Text| -> (usize, usize) { where_.iter().find(|(k, _)| k == v).unwrap().1 };
    let kinds: [Vec<Text>; 2] = [
        ["s8", "u8", "char", "signed char", "unsigned char"].iter().map(|x| cs(x)).collect(),
        ["s16", "u16", "short", "unsigned short"].iter().map(|x| cs(x)).collect(),
    ];
    let mut out: Vec<(Text, Text)> = vec![];
    for group in groups(&members, &edges) {
        for kind in &kinds {
            let hints: Vec<&Text> = group.iter().flat_map(|v| cast_of(v).iter()).filter(|c| kind.contains(c)).collect();
            if hints.is_empty() || group.iter().any(|v| !cast_of(v).iter().any(|c| kind.contains(c))) {
                continue;
            }
            // max(dict.fromkeys(hints), key=hints.count): first of the most frequent, in first-seen order
            let mut uniq: Vec<&Text> = vec![];
            for h in &hints {
                if !uniq.contains(h) {
                    uniq.push(h);
                }
            }
            let mut wanted = uniq[0];
            let mut best = hints.iter().filter(|h| **h == wanted).count();
            for u in &uniq[1..] {
                let c = hints.iter().filter(|h| *h == u).count();
                if c > best {
                    best = c;
                    wanted = u;
                }
            }
            let mut order: Vec<&Text> = group.iter().collect();
            order.sort_by_key(|v| where_of(v).0);
            order.reverse();
            let mut text = source.to_vec();
            for v in order {
                let (a, b) = where_of(v);
                text = cat(&[&text[..a.min(text.len())], wanted, &text[b.min(text.len())..]]);
            }
            let cand = (cs(FAMILY), text.clone());
            if text != source && !out.contains(&cand) {
                out.push(cand);
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_width_group.variants" => {
            if a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
