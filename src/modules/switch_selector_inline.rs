//! switch_selector_inline.py: `v = obj->kind; switch (v)` written as `switch (obj->kind)`, the arms' reads of `v` as case values.
//! Complete.
use super::case_temporary_repairs::{groups, switches};
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, splice, Edit};
use super::wave3_m_util::sub;
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;

const FAMILY: &str = "switch_selector_inline";
const LIMIT: usize = 8;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn mentions(name: &[char]) -> Regex {
    re(&format!(r"(?<![\w.])(?<!->){}\b", esc(name)))
}

/// `_calls(expression)`: a call, an assignment or a step in it.
fn calls(expr: &[char]) -> bool {
    let text = sub(&re(r"\bM2C_FIELD\s*\("), &cs("("), expr, 0);
    re(r"\+\+|--|(?<![=!<>])=(?!=)|(?<![\w])[A-Za-z_]\w*\s*\(|\]\s*\(").search(&text, 0).is_some()
}

fn same_width(clean: &[char], kind: &[char], value: &[char]) -> bool {
    let k: String = kind.iter().collect();
    if ["s32", "u32", "int", "unsigned int"].contains(&k.as_str()) || re(&format!(r"\b{}\b", esc(kind))).search(value, 0).is_some() {
        return true;
    }
    let Some(member) = re(r"(?:->|\.)\s*([A-Za-z_]\w*)$").search(value, 0) else { return false };
    let m = group(value, &member, 1);
    re(&format!(r"\b{}\s+{}\s*;", esc(kind), esc(m))).search(clean, 0).is_some()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    let sws = switches(&clean, opening, end);
    let declaration = re_m(r"^(?P<indent>[ \t]*)(?P<type>(?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)(?P<name>[A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let mut declared: Vec<(Text, Text)> = vec![];
    for m in finditer(&declaration, &clean, opening + 1, end) {
        let n = group(&clean, &m, 3).to_vec();
        let ty = strip(group(&clean, &m, 2)).to_vec();
        match declared.iter_mut().find(|e| e.0 == n) {
            Some(e) => e.1 = ty,
            None => declared.push((n, ty)),
        }
    }
    let region = slice(&clean, opening, end).to_vec();
    let leaves = re(r"(?:^|[;{}])\s*(?:break|continue|return(?:\s+[^;{}]+)?|goto\s+\w+)\s*;\s*\}?\s*$");
    let number = re(r"(?:case\s+)?(-?(?:0[xX][0-9A-Fa-f]+|\d+))[uUlL]*$");
    let trailing = re(r"\bcase\b[^:]*:\s*$");
    let pattern = re(r"(?<![\w.>])(?P<var>[A-Za-z_]\w*)\s*=(?!=)\s*(?P<value>[^;{}]+);\s*switch\s*\(\s*(?P=var)\s*\)\s*(?=\{)");
    let mut result = vec![];
    for hit in pattern.find_all(slice(&clean, 0, end)) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let var = group(&clean, &hit, 1).to_vec();
        let value_raw = group(&clean, &hit, 2).to_vec();
        let Some(kind) = declared.iter().find(|e| e.0 == var).map(|e| e.1.clone()) else { continue };
        if hs < opening || calls(&value_raw) {
            continue;
        }
        if !same_width(&clean, &kind, strip(&value_raw)) {
            continue;
        }
        let before = super::wave3_m_util::rstrip(slice(&clean, opening, hs));
        if let Some(&last) = before.last() {
            if !";{}".contains(last) {
                continue;
            }
        }
        let v = esc(&var);
        if re(&format!(r"(?&)\s*{v}\b|\b{v}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)=)|(?:\+\+|--)\s*{v}\b")).search(&region, 0).is_some() {
            continue;
        }
        let writes = re(&format!(r"(?<![\w.>])\b{v}\s*=(?!=)")).find_all(&region).len();
        if writes != 1 || mentions(&var).search(&value_raw, 0).is_some() {
            continue;
        }
        let Some(body) = sws.iter().find(|b| b.0 == he).copied() else { continue };
        let nested: Vec<(usize, usize)> = sws.iter().filter(|s| body.0 < s.0 && s.1 < body.1).copied().collect();
        let Some(grps) = groups(&clean, body, &nested) else { continue };
        if grps.is_empty() {
            continue;
        }
        let mut reads: Vec<Edit> = vec![];
        let mut bad = false;
        for (index, g) in grps.iter().enumerate() {
            let found = finditer(&mentions(&var), &clean, g.start, g.end);
            if found.is_empty() {
                continue;
            }
            let num = number.match_at(&g.label, 0);
            let previous: Text = if index > 0 { slice(&clean, grps[index - 1].start, grps[index - 1].end).to_vec() } else { vec![] };
            let Some(num) = num else {
                bad = true;
                break;
            };
            if index > 0 {
                let stripped = sub(&trailing, &[], &previous, 0);
                if leaves.search(super::wave3_m_util::rstrip(&stripped), 0).is_none() {
                    bad = true;
                    break;
                }
            }
            let n = group(&g.label, &num, 1).to_vec();
            reads.extend(found.iter().map(|m| (m[0].unwrap(), m[1].unwrap(), n.clone())));
        }
        if bad || mentions(&var).find_all(&region).len() != reads.len() + 3 {
            continue;
        }
        let (vs, ve) = (hit[4].unwrap(), hit[5].unwrap());
        let value = strip(slice(source, vs, ve)).to_vec();
        let semi = (hs..he).rev().find(|&i| clean[i] == ';').map_or(0, |i| i + 1);
        let gap = slice(source, semi, he);
        let tail = match gap.iter().rposition(|&c| c == ')') {
            Some(i) => &gap[i + 1..],
            None => gap,
        };
        let mut head = cs("switch (");
        head.extend_from_slice(&value);
        head.push(')');
        head.extend_from_slice(tail);
        let mut edits = reads;
        edits.push((hs, he, head));
        edits.sort();
        edits.reverse();
        result.push((cs(FAMILY), splice(source.to_vec(), &edits)));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_selector_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
