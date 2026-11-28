//! halfword_byte_pair_split.py: a halfword built from two bytes, written as two statements on a halfword local.
use super::csource::{blank, find, strip};
use super::{cs, escape, rx};
use crate::pyre::{DOTALL, MULTILINE};

type Text = Vec<char>;

const FAMILY: &str = "halfword_byte_pair_split";
const ID: &str = r"[A-Za-z_]\w*";
const WIDE: &str = r"(?:unsigned\s+)?(?:s16|u16|s32|u32|int|long|short)|unsigned";

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn balanced(t: &[char]) -> bool {
    let mut depth: i32 = 0;
    for &c in t {
        depth += (c == '(' || c == '[') as i32 - (c == ')' || c == ']') as i32;
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

/// `(u16)(...)`, `__repair_inline(...)` and plain parentheses around an expression, removed.
fn strip_wrap(t: &[char]) -> Text {
    let mut text = strip(t).to_vec();
    let pats = [
        rx(&[&cs(r"\(\s*(?:u16|unsigned short)\s*\)\s*\((.*)\)\Z")], DOTALL),
        rx(&[&cs(r"__repair_inline\s*\((.*)\)\Z")], DOTALL),
        rx(&[&cs(r"\((.*)\)\Z")], DOTALL),
    ];
    loop {
        let m = pats.iter().find_map(|p| p.match_at(&text, 0));
        let Some(m) = m else { return text };
        let inner = text[m[2].unwrap()..m[3].unwrap()].to_vec();
        if !balanced(&inner) {
            return text;
        }
        text = strip(&inner).to_vec();
    }
}

fn pair(rhs: &[char]) -> Option<(Text, Text, Text)> {
    let expr = strip_wrap(rhs);
    let mut depth: i32 = 0;
    let mut cuts = vec![];
    for (i, &c) in expr.iter().enumerate() {
        depth += (c == '(' || c == '[') as i32 - (c == ')' || c == ']') as i32;
        let prev = if i == 0 { None } else { Some(expr[i - 1]) };
        let next = expr.get(i + 1).copied();
        if depth == 0 && c == '|' && prev != Some('|') && next != Some('|') && next != Some('=') {
            cuts.push(i);
        }
    }
    if cuts.len() != 1 || rx(&[&cs(r"[?:&]|\|\|")], 0).search(&expr, 0).is_some() {
        return None;
    }
    let left = strip(&expr[..cuts[0]]).to_vec();
    let right = strip(&expr[cuts[0] + 1..]).to_vec();
    let mut shifted: Vec<Option<(Text, Text)>> = vec![];
    for part in [&left, &right] {
        let inner = strip_wrap(part);
        let mut at = vec![];
        let mut i = 0;
        while i + 1 < inner.len() {
            if inner[i] == '<' && inner[i + 1] == '<' {
                if balanced(&inner[..i]) {
                    at.push(i);
                }
                i += 2;
            } else {
                i += 1;
            }
        }
        shifted.push(if at.len() == 1 {
            Some((strip(&inner[..at[0]]).to_vec(), strip(&inner[at[0] + 2..]).to_vec()))
        } else {
            None
        });
    }
    if shifted[0].is_some() && shifted[1].is_some() {
        return None;
    }
    if let Some((b, n)) = shifted[1].clone() {
        return Some((left, b, n));
    }
    if let Some((b, n)) = shifted[0].clone() {
        return Some((right, b, n));
    }
    None
}

fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut e = edits.to_vec();
    e.sort();
    let mut source = source.to_vec();
    for (start, end, text) in e.into_iter().rev() {
        source = cat(&[&source[..start], &text, &source[end..]]);
    }
    source
}

/// `variants(source, name)`: `[(family, new_source)]`. The Python's MIPS-only check lives in its REPAIR entry, not here.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let end = sp.1.min(clean.len());
    let body = &clean[sp.0.min(end)..end];
    let Some(op) = body.iter().position(|&c| c == '{') else { return vec![] };
    let opening = sp.0 + op;
    if rx(&[&cs(r"\bvolatile\b")], 0).search(body, 0).is_some() {
        return vec![];
    }
    let statement = rx(&[&cs(&format!(r"(?<=[;{{}}])(\s*)({ID})\s*=\s*([^;{{}}=]+);"))], 0);
    let ct = &clean[..end];
    let mut out: Vec<Text> = vec![];
    let mut pos = opening;
    while let Some(hit) = statement.search(ct, pos) {
        pos = hit[1].unwrap();
        let var = ct[hit[4].unwrap()..hit[5].unwrap()].to_vec();
        let Some((low, high, shift)) = pair(&source[hit[6].unwrap()..hit[7].unwrap()]) else { continue };
        if low.is_empty() || high.is_empty() || shift.is_empty() {
            continue;
        }
        let joined = cat(&[&low, &cs(" "), &high, &cs(" "), &shift]);
        if rx(&[&cs(r"\b"), &var, &cs(r"\b")], 0).search(&joined, 0).is_some() {
            continue;
        }
        let ws = &ct[hit[2].unwrap()..hit[3].unwrap()];
        let indent: Text = match ws.iter().rposition(|&c| c == '\n') {
            Some(i) => ws[i + 1..].to_vec(),
            None => ws.to_vec(),
        };
        let (h2, he) = (hit[4].unwrap(), hit[1].unwrap());
        let decl = rx(&[&cs(r"(?<![\w])("), &cs(WIDE), &cs(r")\s+"), &var, &cs(r"\s*;")], 0)
            .search(&clean[opening..hit[0].unwrap()], 0);
        let mut narrow: Vec<(usize, usize, Text)> = vec![];
        if let Some(d) = &decl {
            if clean[opening + d[2].unwrap()..opening + d[3].unwrap()] != cs("u16")[..] {
                narrow = vec![(opening + d[2].unwrap(), opening + d[3].unwrap(), cs("u16"))];
            }
        }
        let guard = rx(
            &[&cs(r"\s*if\s*\(\s*"), &var, &cs(&format!(r"\s*(?:!=\s*0\s*)?\)\s*\{{\s*(?:{ID}\s*=\s*)?({ID})\s*\(\s*\)"))],
            0,
        );
        let mut argument: Vec<(usize, usize, Text)> = vec![];
        if let Some(call) = guard.match_at(&clean, he) {
            let callee = clean[call[2].unwrap()..call[3].unwrap()].to_vec();
            let decl_call = rx(&[&cs(r"(?<![\w.>])[A-Za-z_][\w\s\*]*\b"), &callee, &cs(r"\s*\(\s*\)\s*;")], 0);
            if decl_call.search(&clean[..sp.0], 0).is_some() {
                argument = vec![(call[1].unwrap() - 1, call[1].unwrap(), cat(&[&var, &cs(")")]))];
            }
        }
        let wide = |h: &[char]| cat(&[&cs("("), h, &cs(") << "), &shift]);
        for (first, second) in [(low.clone(), wide(&high)), (wide(&high), low.clone())] {
            let rep = cat(&[&var, &cs(" = "), &first, &cs(";\n"), &indent, &var, &cs(" |= "), &second, &cs(";")]);
            let edit = vec![(h2, he, rep)];
            for extra in [vec![], narrow.clone(), argument.clone(), [narrow.clone(), argument.clone()].concat()] {
                out.push(apply(source, &[edit.clone(), extra].concat()));
            }
        }
    }
    let mut unique: Vec<(Text, Text)> = vec![];
    for t in out {
        if t != source && !unique.iter().any(|u| u.1 == t) {
            unique.push((cs(FAMILY), t));
        }
    }
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "halfword_byte_pair_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
#[allow(dead_code)]
fn _e(x: &[char]) -> Text {
    escape(x)
}
#[allow(dead_code)]
const _M: u32 = MULTILINE;
