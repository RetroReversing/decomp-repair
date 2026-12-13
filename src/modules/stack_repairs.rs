//! stack_repairs.py: small storage and declaration hypotheses for excess stack frames. `declaration_moves` and `variants`
//! are complete for every argument (`uses` is internal: it returns match objects).
use super::csource::{blank, find};
use super::frame_padding_repairs::declaration_ends;
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, re};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Pair = (Text, Text);

const IDENT: &str = r"[A-Za-z_]\w*";
const SCALAR: &str = r"(?:s8|u8|s16|u16|s32|u32|s64|u64|f32|f64|char|short|int|long|float|double|unsigned\s+(?:char|short|int|long)|signed\s+(?:char|short|int|long))";
const LIMIT: usize = 16;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn lstrip_chars<'a>(t: &'a [char], chars: &str) -> &'a [char] {
    let n = t.iter().position(|c| !chars.contains(*c)).unwrap_or(t.len());
    &t[n..]
}

fn ends_member(t: &[char]) -> bool {
    let n = t.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1);
    let t = &t[..n];
    t.ends_with(&['.']) || t.ends_with(&['-', '>'])
}

/// `uses(text, name)`: the `(start, end)` of each `\bname\b` that is not a member access.
fn uses(text: &[char], name: &[char]) -> Vec<(usize, usize)> {
    re(&format!(r"\b{}\b", st(&escape(name))))
        .find_all(text)
        .into_iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .filter(|&(s, _)| !ends_member(&text[..s]))
        .collect()
}

fn permutations(n: usize) -> Vec<Vec<usize>> {
    fn go(cur: &mut Vec<usize>, used: &mut Vec<bool>, n: usize, out: &mut Vec<Vec<usize>>) {
        if cur.len() == n {
            out.push(cur.clone());
            return;
        }
        for i in 0..n {
            if !used[i] {
                used[i] = true;
                cur.push(i);
                go(cur, used, n, out);
                cur.pop();
                used[i] = false;
            }
        }
    }
    let mut out = vec![];
    go(&mut vec![], &mut vec![false; n], n, &mut out);
    out
}

fn splice(source: &[char], slots: &[(usize, usize)], order: &[Text]) -> Text {
    let (mut out, mut previous) = (vec![], 0);
    for ((a, b), text) in slots.iter().zip(order) {
        out.extend_from_slice(&source[previous..*a]);
        out.extend_from_slice(text);
        previous = *b;
    }
    out.extend_from_slice(&source[previous..]);
    out
}

/// `declaration_moves(source, name)`.
pub fn declaration_moves(source: &[char], name: &[char]) -> Vec<Pair> {
    let Some(part) = view(source, name) else { return vec![] };
    let plain = cs(&format!(r"[ \t]*((?:unsigned[ \t]+|signed[ \t]+)?(?:{SCALAR}))[ \t]+({IDENT})[ \t]*;"));
    let region = &part.clean[part.opening..part.end.min(part.clean.len())];
    let (mut run, mut begin): (Vec<(usize, usize)>, usize) = (vec![], part.opening + 1);
    for end in declaration_ends(&part) {
        let seg: &[char] = if begin <= end { &part.clean[begin..end] } else { &[] };
        let stripped = lstrip_chars(seg, " \t\r\n");
        let hit = fullmatch(&[&plain], 0, stripped);
        if let Some(h) = &hit {
            if uses(region, grp(stripped, h, 2).unwrap()).len() == 1 {
                begin = end;
                continue;
            }
            run.push((end - stripped.len(), end));
        } else if !run.is_empty() {
            break;
        }
        begin = end;
    }
    if run.len() < 3 {
        return vec![];
    }
    let texts: Vec<Text> = run.iter().map(|&(a, b)| source[a..b].to_vec()).collect();
    let n = run.len();
    let orders: Vec<Vec<Text>> = if n <= 4 {
        permutations(n).into_iter().map(|p| p.into_iter().map(|k| texts[k].clone()).collect()).collect()
    } else {
        let mut o = vec![texts.iter().rev().cloned().collect::<Vec<_>>()];
        for index in 0..n {
            for target in [0, n - 1] {
                let mut order: Vec<Text> = (0..n).filter(|&k| k != index).map(|k| texts[k].clone()).collect();
                order.insert(target, texts[index].clone());
                o.push(order);
            }
        }
        o
    };
    let mut result: Vec<Pair> = vec![];
    for order in orders {
        let item = (cs("local_declaration_order"), splice(source, &run, &order));
        if order != texts && !result.contains(&item) {
            result.push(item);
        }
    }
    result
}

fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut sorted = edits.to_vec();
    sorted.sort();
    sorted.reverse();
    let mut text = source.to_vec();
    for (a, b, value) in sorted {
        let mut out = text[..a.min(text.len())].to_vec();
        out.extend(value);
        out.extend_from_slice(&text[b.min(text.len())..]);
        text = out;
    }
    text
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<Pair> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let sig = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*{{", st(&escape(name))));
    let Some(signature) = sig.search(&clean[span.0..span.1], 0) else { return vec![] };
    let opening = span.0 + signature[1].unwrap() - 1;
    let body = &clean[opening + 1..span.1];
    if body.contains(&'#') || re(r"\b(?:asm|__asm__|__asm|goto)\b").search(body, 0).is_some() {
        return vec![];
    }
    let decl = re(&format!(r"\s*(register\s+)?((?:{SCALAR}\s*\**|{IDENT}\s*\*+))(?:\s+|(?<=\*))({IDENT})\s*;"));
    let (mut declarations, mut pos): (Vec<Vec<Option<usize>>>, usize) = (vec![], 0);
    while let Some(m) = decl.match_at(body, pos) {
        pos = m[1].unwrap();
        declarations.push(m);
    }
    let moves = declaration_moves(source, name);
    if declarations.is_empty() {
        return moves;
    }
    let mut result: Vec<Pair> = vec![];
    let mut emit = |family: &str, edits: Vec<(usize, usize, Text)>| {
        let text = apply(source, &edits);
        if text != source && !result.iter().any(|r| r.1 == text) {
            result.push((cs(family), text));
        }
    };
    let name_of = |d: &Vec<Option<usize>>| body[d[6].unwrap()..d[7].unwrap()].to_vec();
    let mut unused: Vec<(usize, usize, Text)> = vec![];
    for d in &declarations {
        if uses(body, &name_of(d)).len() == 1 {
            let (a, b) = (opening + 1 + d[0].unwrap(), opening + 1 + d[1].unwrap());
            let v: Text = (0..b - a).map(|i| if py_isspace(clean[a + i]) { source[a + i] } else { ' ' }).collect();
            unused.push((a, b, v));
            emit("unused_scalar_local", vec![unused.last().unwrap().clone()]);
        }
    }
    if unused.len() > 1 {
        emit("unused_scalar_local", unused.clone());
    }
    for d in declarations.iter().take(6) {
        let var = name_of(d);
        if re(&format!(r"(?&)\s*{}\b", st(&escape(&var)))).search(body, 0).is_some() {
            continue;
        }
        let has = d[2].is_some();
        let a = opening + 1 + if has { d[2].unwrap() } else { d[4].unwrap() };
        let b = if has { opening + 1 + d[3].unwrap() } else { a };
        emit("local_storage", vec![(a, b, if has { vec![] } else { cs("register ") })]);
    }
    let params: Text = clean[span.0 + signature[2].unwrap()..span.0 + signature[3].unwrap()].to_vec();
    let pre = re(&format!(r"(?:^|,)\s*(register\s+)?(?:{SCALAR}\s*\**|{IDENT}\s*\*+)(?:\s+|(?<=\*))({IDENT})\s*(?=,|$)"));
    let found = finditer(&pre, &params, 0, params.len());
    for p in found.iter().take(3) {
        let pname = grp(&params, p, 2).unwrap();
        if re(&format!(r"(?&)\s*{}\b", st(&escape(pname)))).search(body, 0).is_some() {
            continue;
        }
        let base = span.0 + signature[2].unwrap();
        let (a, b);
        if p[2].is_some() {
            a = base + p[2].unwrap();
            b = base + p[3].unwrap();
        } else {
            let whole = &params[p[0].unwrap()..p[1].unwrap()];
            a = base + p[0].unwrap() + whole.len() - lstrip_chars(whole, " ,\t\r\n").len();
            b = a;
        }
        emit("parameter_storage", vec![(a, b, if p[2].is_some() { vec![] } else { cs("register ") })]);
    }
    for pair in declarations.windows(2).take(12) {
        let (first, second) = (&pair[0], &pair[1]);
        let (a, b) = (opening + 1 + first[4].unwrap(), opening + 1 + first[1].unwrap());
        let (c, d) = (opening + 1 + second[4].unwrap(), opening + 1 + second[1].unwrap());
        if first[2].is_some() || second[2].is_some() {
            continue;
        }
        emit("local_declaration_order", vec![(a, b, source[c..d].to_vec()), (c, d, source[a..b].to_vec())]);
    }
    let mut swaps: Vec<Pair> = result.iter().filter(|r| r.0 == cs("local_declaration_order")).cloned().collect();
    let other: Vec<Pair> = result.iter().filter(|r| r.0 != cs("local_declaration_order")).cloned().collect();
    for r in &moves {
        if !swaps.contains(r) {
            swaps.push(r.clone());
        }
    }
    swaps.extend(other);
    swaps.truncate(LIMIT + moves.len());
    swaps
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "stack_repairs.declaration_moves" => Some(list(&declaration_moves(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
