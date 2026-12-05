//! integer_chain_stage.py: stage a left-leaning signed integer expression chain into step-by-step assignments.
use super::c_scan::close;
use super::cs;
use super::csource::{blank, find, strip};
use super::pattern_repairs::{finditer, group, re};
use super::wave3_m_util::{find_ch, fullmatch};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "integer_chain_stage";
const ID: &str = r"[A-Za-z_]\w*";
const LIMIT: usize = 16;
const LEVELS: [&[&str]; 6] = [&["|"], &["^"], &["&"], &["<<", ">>"], &["+", "-"], &["*"]];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn signed_names(text: &[char]) -> BTreeSet<Text> {
    let signed_re = re(r"\b(?:s32|int|signed\s+int)\b([^;(){}]*);");
    let unsig_re = re(r"\bunsigned\s*$");
    let id_pat = cs(ID);
    let mut out = BTreeSet::new();
    for hit in signed_re.find_all(text) {
        if unsig_re.search(&text[..hit[0].unwrap()], 0).is_some() {
            continue;
        }
        for part in group(text, &hit, 1).split(|&c| c == ',') {
            let name = strip(part.split(|&c| c == '=').next().unwrap_or(&[]));
            if fullmatch(&[&id_pat], 0, name).is_some() {
                out.insert(name.to_vec());
            }
        }
    }
    out
}

fn unwrap(t: &[char]) -> Text {
    let mut text = strip(t).to_vec();
    let cast_re = re(r"\(\s*(?:s32|int)\s*\)\s*(?=\()");
    loop {
        if text.starts_with(&['(']) && close(&text, 0, &['('], &[')']) == Some((text.len() - 1) as isize) {
            text = strip(&text[1..text.len() - 1]).to_vec();
            continue;
        }
        if let Some(cast) = cast_re.match_at(&text, 0) {
            let ce = cast[1].unwrap();
            if close(&text, ce as isize, &['('], &[')']) == Some((text.len() - 1) as isize) {
                text = text[ce..].to_vec();
                continue;
            }
        }
        return text;
    }
}

fn mask(expr: &[char]) -> Text {
    let casts_re = re(&format!(
        r"\(\s*(?:(?:struct\s+)?{ID}[\s*]*\*|s8|s16|s32|u8|u16|int|short|char)\s*\)(?=\s*[\w(*&-])"
    ));
    let mut text = Vec::with_capacity(expr.len());
    let mut pos = 0;
    for m in casts_re.find_all(expr) {
        text.extend_from_slice(&expr[pos..m[0].unwrap()]);
        text.resize(text.len() + (m[1].unwrap() - m[0].unwrap()), ' ');
        pos = m[1].unwrap();
    }
    text.extend_from_slice(&expr[pos..]);
    let group_re = re(r"\([^()\[\]]*\)|\[[^()\[\]]*\]");
    loop {
        let matches = group_re.find_all(&text);
        if matches.is_empty() {
            break;
        }
        let mut next = Vec::with_capacity(text.len());
        let mut at = 0;
        for m in matches {
            next.extend_from_slice(&text[at..m[0].unwrap()]);
            next.resize(next.len() + (m[1].unwrap() - m[0].unwrap()), '_');
            at = m[1].unwrap();
        }
        next.extend_from_slice(&text[at..]);
        text = next;
    }
    text
}

fn is_binary_op(tok: &str) -> bool {
    matches!(tok, "|" | "^" | "&" | "<<" | ">>" | "+" | "-" | "*")
}

fn split_expr(expr: &[char]) -> Option<(Text, String, Text)> {
    let masked = mask(expr);
    let token_re = re(r"<<=?|>>=?|->|&&|\|\||[=!<>]=|\+\+|--|[-+*/%&|^<>?:=!,~]");
    let word_re = re(r"\w\s*$");
    let mut found: Vec<(usize, String)> = Vec::new();
    for hit in token_re.find_all(&masked) {
        let hs = hit[0].unwrap();
        let token = st(group(&masked, &hit, 0));
        if token == "->" {
            continue;
        }
        let binary = word_re.search(&masked[..hs], 0).is_some();
        if !is_binary_op(&token) {
            if token == "~" || token == "!" || (token == "-" && !binary) {
                continue;
            }
            return None;
        }
        if binary {
            found.push((hs, token));
        } else if !matches!(token.as_str(), "-" | "+" | "*" | "&") {
            return None;
        }
    }
    for level in LEVELS {
        if let Some((i, op)) = found.iter().rev().find(|(_, op)| level.contains(&op.as_str())) {
            return Some((
                strip(&expr[..*i]).to_vec(),
                op.clone(),
                strip(&expr[i + op.len()..]).to_vec(),
            ));
        }
    }
    None
}

fn pure(operand: &[char], helpers: &BTreeSet<Text>) -> bool {
    if re(r"\+\+|--|(?<![=!<>])=(?!=)|\?").search(operand, 0).is_some() {
        return false;
    }
    let call_re = re(&format!(r"({ID})\s*\("));
    for hit in call_re.find_all(operand) {
        let callee = group(operand, &hit, 1);
        if !helpers.contains(callee)
            && !["sizeof", "s8", "s16", "s32", "u8", "u16"].iter().any(|k| cs(k) == callee)
        {
            return false;
        }
    }
    true
}

fn chain(expr: &[char], name: &[char], helpers: &BTreeSet<Text>) -> Option<Vec<(Option<String>, Text)>> {
    let mut steps: Vec<(String, Text)> = Vec::new();
    let mut current = unwrap(expr);
    let name_re = re(&format!(r"\b{}\b", st(name)));
    while let Some((left, op, right)) = split_expr(&current) {
        if name_re.search(&right, 0).is_some() || !pure(&right, helpers) {
            return None;
        }
        steps.push((op, unwrap(&right)));
        current = unwrap(&left);
    }
    if steps.len() < 2 || !pure(&current, helpers) {
        return None;
    }
    if current != name && name_re.search(&current, 0).is_some() {
        return None;
    }
    let mut out = Vec::with_capacity(steps.len() + 1);
    out.push((None, current));
    for (op, right) in steps.into_iter().rev() {
        out.push((Some(op), right));
    }
    Some(out)
}

fn operand(text: &[char]) -> String {
    let op_pat = cs(&format!(r"-?[\w.]+|{ID}(?:->{ID}|\.{ID}|\[[^\[\]]*\]|\([^()]*\))*"));
    if fullmatch(&[&op_pat], 0, text).is_some() {
        st(text)
    } else {
        format!("({})", st(text))
    }
}

fn staged(name: &[char], chain: &[(Option<String>, Text)], indent: &[char]) -> Text {
    let ns = st(name);
    let first = &chain[0].1;
    let op1 = chain[1].0.as_ref().unwrap();
    let r1 = &chain[1].1;
    let mut lines = vec![format!("{ns} = {} {op1} {};", operand(first), operand(r1))];
    for (op, right) in &chain[2..] {
        lines.push(format!("{ns} {}= {};", op.as_ref().unwrap(), st(right)));
    }
    let sep = format!("\n{}", st(indent));
    cs(&lines.join(&sep))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span.0, span.1) else { return vec![] };
    let body = &clean[span.0..span.1];
    if re(r"\bvolatile\b").search(body, 0).is_some() {
        return vec![];
    }
    let names = signed_names(body);
    let unsigned_decl_re = re(&format!(r"\b(?:u8|u16|u32|u64|unsigned(?:\s+(?:char|short|int|long))?)\b[\s*]+({ID})"));
    let unsigned: BTreeSet<Text> = unsigned_decl_re
        .find_all(&clean)
        .into_iter()
        .map(|m| group(&clean, &m, 1).to_vec())
        .collect();
    let pure_re = re(&format!(
        r"\bstatic\s+(?:__inline__|inline)\s+(?:s8|s16|s32|int)\s+({ID})\s*\([^()]*\)\s*\{{\s*return\b([^;{{}}]*);\s*\}}"
    ));
    let unsigned_re = re(r"\b(?:u32|u64|size_t)\b|\bunsigned\b|\b(?:0x[0-9A-Fa-f]+|\d+)[uU][lL]*\b");
    let empty_helpers = BTreeSet::new();
    let helpers: BTreeSet<Text> = pure_re
        .find_all(&clean)
        .into_iter()
        .filter_map(|hit| {
            let ret = group(&clean, &hit, 2);
            (pure(ret, &empty_helpers) && unsigned_re.search(ret, 0).is_none())
                .then(|| group(&clean, &hit, 1).to_vec())
        })
        .collect();

    let stmt_re = re(&format!(r"(?<=[;{{}}])(\s*)({ID})\s*=(?![=])\s*([^;{{}}=]+);"));
    let id_re = re(ID);
    let mut found: Vec<(usize, usize, Text, Vec<(Option<String>, Text)>, Text)> = Vec::new();
    for hit in finditer(&stmt_re, &clean, opening, span.1) {
        let var = group(&clean, &hit, 2);
        let rhs = group(&clean, &hit, 3);
        if !names.contains(var)
            || unsigned_re.search(rhs, 0).is_some()
            || id_re.find_all(rhs).iter().any(|m| unsigned.contains(group(rhs, m, 0)))
        {
            continue;
        }
        if let Some(ch) = chain(rhs, var, &helpers) {
            let ws = group(&clean, &hit, 1);
            let indent = ws.rsplit(|&c| c == '\n').next().unwrap_or(&[]).to_vec();
            found.push((hit[4].unwrap(), hit[1].unwrap(), var.to_vec(), ch, indent));
        }
    }
    found.truncate(LIMIT);
    let mut out: Vec<Text> = found
        .iter()
        .map(|(start, end, var, ch, indent)| {
            let mut next = source[..*start].to_vec();
            next.extend_from_slice(&staged(var, ch, indent));
            next.extend_from_slice(&source[*end..]);
            next
        })
        .collect();
    if found.len() > 1 {
        let mut joined = source.to_vec();
        for (start, end, var, ch, indent) in found.iter().rev() {
            let mut next = joined[..*start].to_vec();
            next.extend_from_slice(&staged(var, ch, indent));
            next.extend_from_slice(&joined[*end..]);
            joined = next;
        }
        out.push(joined);
    }
    out.into_iter()
        .filter(|child| child.as_slice() != source)
        .map(|child| (FAMILY.to_string(), child))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "integer_chain_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&cs(f)), s(t)])
        })),
        _ => None,
    }
}
