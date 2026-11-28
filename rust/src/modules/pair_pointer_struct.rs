//! pair_pointer_struct.py: two neighbouring scalar globals reached through a pointer, written as the two members of a
//! record. Complete for every argument of `variants(source, name, header='')`.
use super::csource::find;
use super::integer_repair_support::{edit, view, INTEGER};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{grp, span};
use super::{cs, escape};
use crate::scan::py_isalnum;
use std::collections::{BTreeSet, HashMap};

type Text = Vec<char>;

const FAMILY: &str = "pair_pointer_struct";
const LIMIT: usize = 2;
const ID: &str = r"[A-Za-z_]\w*";
const TYPE_WORDS: [&str; 18] = ["s8", "u8", "s16", "u16", "s32", "u32", "f32", "f64", "int", "char", "short", "long", "unsigned", "signed",
                                "const", "volatile", "void", "float"];

fn words(t: &[char]) -> Vec<Text> {
    re(r"[A-Za-z_]\w*").find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn norm(t: &[char]) -> Text {
    t.split(|&c| crate::scan::py_isspace(c)).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(&' ')
}

/// `_derefs(body, x)`: spans of each `*x` that is a dereference.
fn derefs(body: &[char], x: &[char]) -> Vec<(usize, usize)> {
    let xs: String = escape(x).iter().collect();
    let words_ok: BTreeSet<Text> = TYPE_WORDS.iter().chain(["double"].iter()).map(|w| cs(w)).collect();
    let mut found = vec![];
    for u in finditer(&re(&format!(r"\*[ \t]*{xs}\b")), body, 0, body.len()) {
        let (s, e) = (u[0].unwrap(), u[1].unwrap());
        let before = super::wave3_m_util::rstrip(&body[..s]);
        if before.last() == Some(&')') {
            let (mut depth, mut at) = (0i64, before.len());
            while at > 0 {
                at -= 1;
                depth += (before[at] == ')') as i64 - (before[at] == '(') as i64;
                if depth == 0 {
                    break;
                }
            }
            let inner = slice(before, at + 1, before.len() - 1);
            let w = words(inner);
            let set: BTreeSet<Text> = w.into_iter().collect();
            if set.is_empty() || !(set.is_subset(&words_ok) || super::wave3_m_util::rstrip(inner).last() == Some(&'*')) {
                continue;
            }
        } else if let Some(&l) = before.last() {
            if py_isalnum(l) || l == '_' || l == ']' {
                continue;
            }
        }
        found.push((s, e));
    }
    found
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some(top) = find(source, name) else { return vec![] };
    let set = re_m(&format!(
        r"^([ \t]*)({ID})[ \t]*=[ \t]*&[ \t]*({ID})[ \t]*;[ \t]*\n([ \t]*)({ID})[ \t]*=[ \t]*\2[ \t]*\+[ \t]*1[ \t]*;[ \t]*\n"));
    let ext = re_m(&format!(r"^[ \t]*extern\s+({INTEGER})\s+({ID})\s*;"));
    let ptr = re_m(&format!(r"^([ \t]*)({INTEGER})[ \t]*\*[ \t]*({ID})[ \t]*;[ \t]*$"));
    let mut head = header.to_vec();
    head.push('\n');
    head.extend_from_slice(&part.clean[..part.opening]);
    let mut kinds: HashMap<Text, Text> = HashMap::new();
    for h in finditer(&ext, &head, 0, head.len()) {
        kinds.insert(grp(&head, &h, 2).unwrap().to_vec(), grp(&head, &h, 1).unwrap().to_vec());
    }
    let mut pointers: HashMap<Text, Vec<Option<usize>>> = HashMap::new();
    for h in finditer(&ptr, &part.clean, part.opening + 1, part.end) {
        pointers.insert(grp(&part.clean, &h, 3).unwrap().to_vec(), h);
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&set, &part.clean, part.opening + 1, part.end) {
        let c = &part.clean;
        let (x, y, glob) = (grp(c, &hit, 2).unwrap(), grp(c, &hit, 5).unwrap(), grp(c, &hit, 3).unwrap());
        if !kinds.contains_key(glob) || !pointers.contains_key(x) || !pointers.contains_key(y) || x == y {
            continue;
        }
        let kind = &kinds[glob];
        let (px, py) = (&pointers[x], &pointers[y]);
        if norm(grp(c, px, 2).unwrap()) != norm(kind) || grp(c, py, 2).unwrap() != grp(c, px, 2).unwrap() {
            continue;
        }
        let base = px[1].unwrap();
        let body = &c[base..part.end];
        let uses = derefs(body, x);
        let mut plain = body.to_vec();
        for &(s, e) in uses.iter().rev() {
            let mut n = plain[..s].to_vec();
            n.push(' ');
            n.extend_from_slice(&plain[e..]);
            plain = n;
        }
        let xs: String = escape(x).iter().collect();
        let moves = re(&format!(r"\b{xs}\b\s*(?:\+\+|--|[-+]=|\[)|(?:\+\+|--)\s*{xs}\b"));
        if uses.len() < 2 || moves.search(&plain, 0).is_some() {
            continue;
        }
        let mut record = cs("Pair_");
        record.extend_from_slice(glob);
        let rs: String = escape(&record).iter().collect();
        if re(&format!(r"\b{rs}\b")).search(source, 0).is_some() {
            continue;
        }
        let j = |p: &[&[char]]| -> Text { p.iter().flat_map(|q| q.iter().copied()).collect() };
        let mut edits: Vec<Edit> = vec![
            (top.0, top.0, j(&[&cs("typedef struct { "), kind, &cs(" a; "), kind, &cs(" b; } "), &record, &cs(";\n\n")])),
            (span(px, 2).0, span(px, 3).1, j(&[&record, &cs(" *"), x])),
            (hit[0].unwrap(), hit[1].unwrap(),
             j(&[grp(c, &hit, 1).unwrap(), x, &cs(" = ("), &record, &cs(" *) &"), glob, &cs(";\n"), grp(c, &hit, 4).unwrap(), y, &cs(" = &"), x, &cs("->b;\n")])),
        ];
        for &(s, e) in &uses {
            edits.push((base + s, base + e, j(&[x, &cs("->a")])));
        }
        let pair = (cs(FAMILY), edit(source, &edits));
        if !out.contains(&pair) {
            out.push(pair);
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pair_pointer_struct.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
