//! join_initializer_sink_repairs.py: a constant assigned before an `if`, read only after a `goto` join, moved down to the join.
//! Complete for every argument of `variants(source, name)` (the Python's `_depth` is internal and starts at 0). A constant that
//! is a non-ASCII-digit number (`int(text, 0)` accepting it) is the one thing read differently: such a value is not a store
//! constant above 0x7F here.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{int0, rfind_ch};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "join_initializer_sink";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

type Parts = (usize, usize, Option<usize>, Option<usize>, usize);

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn statement(clean: &[char], at: usize) -> Option<Parts> {
    let m = re(r"\s*if\s*\(").match_at(clean, at)?;
    let paren = (m[0].unwrap()..m[1].unwrap()).rev().find(|&i| clean[i] == '(')?;
    let cond_end = close(clean, paren, '(', ')').filter(|&c| c != 0)?;
    let m = re(r"\s*\{").match_at(clean, cond_end)?;
    let then_start = m[1].unwrap() - 1;
    let then_end = close(clean, then_start, '{', '}').filter(|&c| c != 0)?;
    let Some(m) = re(r"\s*else\s*\{").match_at(clean, then_end) else {
        return Some((then_start, then_end, None, None, then_end));
    };
    let else_start = m[1].unwrap() - 1;
    let else_end = close(clean, else_start, '{', '}').filter(|&c| c != 0)?;
    Some((then_start, then_end, Some(else_start), Some(else_end), else_end))
}

fn enclosing(clean: &[char], at: usize, lo: usize) -> usize {
    let mut depth = 0;
    let mut pos = at as isize - 1;
    while pos >= lo as isize {
        match clean[pos as usize] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 { return pos as usize; }
                depth -= 1;
            }
            _ => {}
        }
        pos -= 1;
    }
    lo
}

fn assigned_before_goto(clean: &[char], var: &str, region_start: usize, goto_at: usize) -> bool {
    let block = enclosing(clean, goto_at, region_start);
    re(&format!(r"\b{var}\s*=(?!=)")).search(slice(clean, block, goto_at), 0).is_some()
}

fn contains_sub(hay: &[char], needle: &str) -> bool {
    super::wave3_m_util::find_sub(hay, &cs(needle), 0).is_some()
}

struct Join {
    label_at: usize,
    label: Text,
    goto_start: usize,
    goto_end: usize,
    arm: bool,
}

fn joins(clean: &[char], var: &str, parts: Parts, statement_end: usize, end: usize) -> Vec<Join> {
    let (then_start, then_end, else_start, else_end, _) = parts;
    let mut found = vec![];
    let label_re = re_m(&format!(r"^[ \t]*({IDENT}):"));
    let var_re = re(&format!(r"\b{var}\b"));
    if let (Some(es), Some(ee)) = (else_start, else_end) {
        for (is, ie, gs, ge) in [(es, ee, then_start, then_end), (then_start, then_end, es, ee)] {
            let inside = slice(clean, is, ie);
            let Some(label) = label_re.search(inside, 0) else { continue };
            let name = &inside[label[2].unwrap()..label[3].unwrap()];
            if contains_sub(slice(clean, gs, ge), &format!("goto {};", st(name))) {
                let before = slice(clean, is, is + label[0].unwrap());
                if var_re.search(before, 0).is_none() && var_re.search(slice(clean, statement_end, end), 0).is_none() {
                    found.push(Join { label_at: is + label[0].unwrap(), label: name.to_vec(), goto_start: gs, goto_end: ge, arm: true });
                }
            }
        }
    }
    let after = slice(clean, statement_end, end);
    if let Some(tail) = label_re.search(after, 0) {
        let whole = &after[tail[0].unwrap()..tail[1].unwrap()];
        let name = &after[tail[2].unwrap()..tail[3].unwrap()];
        if re(r"\b(?:case|default)\b").search(whole, 0).is_none() && name != cs("default") {
            let at = statement_end + tail[0].unwrap();
            let between = slice(clean, statement_end, at);
            if contains_sub(slice(clean, parts.0, statement_end), &format!("goto {};", st(name)))
                && var_re.search(between, 0).is_none()
                && re(r"\b(?:goto|return)\b|[{}]").search(between, 0).is_none()
            {
                found.push(Join { label_at: at, label: name.to_vec(), goto_start: parts.0, goto_end: statement_end, arm: false });
            }
        }
    }
    found
}

fn literal(clean: &[char], opening: usize, end: usize, value: &[char]) -> Option<Text> {
    if super::wave3_m_util::fullmatch(&[&cs(NUMBER)], 0, value).is_some() {
        return None;
    }
    let esc = st(&escape(value));
    let decl = re_m(&format!(r"^[ \t]*(?:int|s32|u32|u8|u16|s16)\s+{esc}\s*=\s*({NUMBER})\s*;")).search(slice(clean, opening, end), 0)?;
    let base = slice(clean, opening, end);
    Some(base[decl[2].unwrap()..decl[3].unwrap()].to_vec())
}

fn replace_first(text: &[char], old: &[char], new: &[char]) -> Text {
    match super::wave3_m_util::find_sub(text, old, 0) {
        Some(p) => [&text[..p], new, &text[p + old.len()..]].concat(),
        None => text.to_vec(),
    }
}

fn uses(text: &[char], name: &[char], lit: &[char]) -> Text {
    let r = re(&format!(r"(=\s*){}(\s*;)", st(&escape(name))));
    let mut out = vec![];
    let mut last = 0;
    for m in r.find_all(text) {
        out.extend_from_slice(&text[last..m[0].unwrap()]);
        out.extend_from_slice(&text[m[2].unwrap()..m[3].unwrap()]);
        out.extend_from_slice(lit);
        out.extend_from_slice(&text[m[4].unwrap()..m[5].unwrap()]);
        last = m[1].unwrap();
    }
    out.extend_from_slice(&text[last..]);
    out
}

fn unsigned_stores(text: &[char], var: &[char]) -> Text {
    let r = re(&format!(r"\*\s*\(\s*\(\s*s8\s*\*\s*\)[^;=]*\)\s*=\s*({NUMBER}|{IDENT})\s*;"));
    let mut out = vec![];
    let mut last = 0;
    for m in r.find_all(text) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&text[last..s]);
        last = e;
        let whole = &text[s..e];
        let value = &text[m[2].unwrap()..m[3].unwrap()];
        let big = matches!(int0(value), Ok(Some(n)) if 0x7F < n && n <= 0xFF);
        if value != var && !big {
            out.extend_from_slice(whole);
        } else {
            out.extend_from_slice(&replace_first(whole, &cs("s8"), &cs("u8")));
        }
    }
    out.extend_from_slice(&text[last..]);
    out
}

fn variants_at(source: &[char], name: &[char], depth: usize) -> Vec<Text> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = slice(&clean, span.0, span.1).iter().position(|&c| c == '{').map(|p| p + span.0) else { return vec![] };
    let end = match close(&clean, opening, '{', '}') { Some(e) if e != 0 => e, _ => return vec![] };
    let assign = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*({NUMBER}|{IDENT})\s*;[ \t]*\n"));
    let mut result: Vec<Text> = vec![];
    let mut firsts: Vec<Text> = vec![];
    for hit in finditer(&assign, &clean, opening, end) {
        let var = st(&clean[hit[4].unwrap()..hit[5].unwrap()]);
        let value: Text = clean[hit[6].unwrap()..hit[7].unwrap()].to_vec();
        let var_re = re(&format!(r"\b{var}\b"));
        let mut at = hit[1].unwrap();
        let mut parts = statement(&clean, at);
        let step_re = re(&format!(r"[ \t]*(?!if\b)(?!{IDENT}:)[^{{}};\n]*;[ \t]*\n"));
        let stop_re = re(&format!(r"\b{var}\b|\b(?:goto|return)\b"));
        while parts.is_none() {
            let Some(step) = step_re.match_at(&clean, at) else { break };
            if stop_re.search(&clean[step[0].unwrap()..step[1].unwrap()], 0).is_some() { break; }
            at = step[1].unwrap();
            parts = statement(&clean, at);
        }
        let Some(parts) = parts else { continue };
        let statement_end = parts.4;
        if var_re.search(slice(&clean, at, parts.0), 0).is_some() { continue; }
        for j in joins(&clean, &var, parts, statement_end, end) {
            let lab = st(&j.label);
            let gotos: Vec<usize> = re(&format!(r"goto {lab};")).find_all(slice(&clean, j.goto_start, j.goto_end)).iter().map(|m| m[0].unwrap()).collect();
            if re(&format!(r"goto {lab};")).find_all(slice(&clean, opening, end)).len() != gotos.len()
                || gotos.iter().any(|g| !assigned_before_goto(&clean, &var, j.goto_start, j.goto_start + g))
            {
                continue;
            }
            let then = slice(&clean, j.goto_start, j.goto_end);
            if j.arm {
                let eq = re(r"\s*=(?!=)");
                if var_re.find_all(then).iter().any(|m| eq.match_at(slice_from(then, m[1].unwrap()), 0).is_none()) {
                    continue;
                }
            }
            let indent: Text = clean[j.label_at.min(clean.len())..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let assign_text = cs(&format!("{var} = {};\n", st(&value)));
            let sunk: Text = [
                slice(source, 0, hit[0].unwrap()), slice(source, hit[1].unwrap(), at), slice(source, at, j.label_at), &indent,
                &assign_text, slice_from(source, j.label_at),
            ]
            .concat();
            let lit = literal(&clean, opening, end, &value);
            let mut children = vec![sunk.clone()];
            if let Some(lit) = &lit {
                let swapped = replace_first(&sunk, &cs(&format!("{var} = {};", st(&value))), &cs(&format!("{var} = {};", st(lit))));
                children.push(uses(&swapped, &value, lit));
            }
            let last = unsigned_stores(children.last().unwrap(), &cs(&var));
            children.push(last);
            for child in &children {
                if child != source && !result.contains(child) {
                    result.push(child.clone());
                }
            }
            firsts.push(children[0].clone());
            break;
        }
    }
    if depth < 2 {
        for first in &firsts {
            for child in variants_at(first, name, depth + 1) {
                if child != source && !result.contains(&child) {
                    result.push(child);
                }
            }
        }
    }
    result.truncate(12);
    result
}

/// `variants(source, name)`: `[(family, text), ...]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    variants_at(source, name, 0).into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_initializer_sink_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
#[allow(dead_code)]
fn _unused() { let _ = rfind_ch; }
