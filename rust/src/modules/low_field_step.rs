//! low_field_step.py: a counter kept in a word's low bits, stepped with the field read first into its own local.
//! `variants` is complete for every argument the Python accepts.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::cs;

const FAMILY: &str = "low_field_step";
const LIMIT: usize = 4;
const LOCAL: &str = "__repair_low";
const K: &str = r"(?:0x[0-9a-fA-F]+|\d+)";
type Text = Vec<char>;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

fn whole(text: &[char]) -> bool {
    text.first() == Some(&'(') && matches!(close(text, 0, '(', ')'), Some(c) if c == text.len() || c + 1 == text.len())
}

fn remove_ws(text: &[char]) -> Text {
    text.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

/// `_bare`.
fn bare(text: &[char]) -> Text {
    let mut text = remove_ws(text);
    let cast = re(r"\((?:u8|u16|u32|s8|s16|s32|int|unsignedshort|unsignedchar)\)");
    loop {
        if let Some(c) = cast.match_at(&text, 0) {
            text = text[c[1].unwrap()..].to_vec();
        } else if whole(&text) {
            text = text[1..text.len() - 1].to_vec();
        } else {
            return text;
        }
    }
}

fn full(pattern: &str, text: &[char]) -> bool {
    re(&format!(r"\A(?:{pattern})\Z")).search(text, 0).is_some()
}

fn unwrapped(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    while whole(&text) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    text
}

/// `_top(text, operators)`.
fn top(text: &[char], operators: &str) -> Vec<usize> {
    let (mut depth, mut found) = (0i64, vec![]);
    for (i, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if depth == 0 && operators.contains(c) && i > 0 {
            let pair_before = (text[i - 1], c) == ('|', '|');
            let pair_after = text.get(i + 1).map_or(String::new(), |&n| format!("{c}{n}"));
            if !pair_before && pair_after != "->" && pair_after != "&&" && pair_after != "||" {
                found.push(i);
            }
        }
    }
    found
}

fn split(text: &[char]) -> Option<(Text, Text)> {
    let at = top(text, "|");
    if at.len() == 1 { Some((strip(&text[..at[0]]).to_vec(), strip(&text[at[0] + 1..]).to_vec())) } else { None }
}

fn binary(text: &[char], operators: &str) -> Option<(Text, char, Text)> {
    let text = unwrapped(text);
    let at = top(&text, operators);
    let last = *at.last()?;
    Some((strip(&text[..last]).to_vec(), text[last], strip(&text[last + 1..]).to_vec()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = slice(&clean, sp.0, sp.1).iter().position(|&c| c == '{').map(|p| sp.0 + p) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let load = re_m(
        r"^(?P<ind>[ \t]*)(?P<t>[A-Za-z_]\w*)\s*=\s*(?P<value>[^=;\n][^;\n]*);[ \t]*\n[ \t]*(?P<lhs>[^;=\n]+?)\s*=(?!=)\s*(?P<rhs>[^;\n]+);",
    );
    let n = |k: &str| load.names[k];
    let mut result: Vec<(String, Text)> = vec![];
    for hit in finditer(&load, &clean, opening, end) {
        let sl = |k: usize| slice(source, span(&hit, k).0, span(&hit, k).1);
        let t = slice(&clean, span(&hit, n("t")).0, span(&hit, n("t")).1).to_vec();
        let ts: String = t.iter().collect();
        let value = strip(sl(n("value"))).to_vec();
        let lhs = strip(sl(n("lhs"))).to_vec();
        let rhs = sl(n("rhs")).to_vec();
        if bare(&value) != bare(&lhs) {
            continue;
        }
        let keep = format!(r"\(\s*{ts}\s*&\s*(?P<keep>{K})\s*\)");
        let step = format!(r"\(\s*\(\s*{ts}\s*&\s*(?P<low>{K})\s*\)\s*(?P<op>[-+])\s*(?P<by>{K})\s*\)");
        let (r1, r2) = (re(&format!(r"{keep}\s*\|\s*{step}")), re(&format!(r"{step}\s*\|\s*{keep}")));
        let (shape, rg) = match r1.search(&rhs, 0) {
            Some(m) => (m, &r1),
            None => match r2.search(&rhs, 0) {
                Some(m) => (m, &r2),
                None => continue,
            },
        };
        let wordt = re(&format!(r"\b{ts}\b"));
        if finditer(&wordt, &rhs, 0, rhs.len()).len() != 2 {
            continue;
        }
        let after = slice(&clean, span(&hit, 0).1, end);
        if let Some(later) = wordt.search(after, 0) {
            if re(r"\s*=(?!=)").match_at(&after[later[1].unwrap()..], 0).is_none() {
                continue;
            }
        }
        let g = |k: &str| slice(&rhs, span(&shape, rg.names[k]).0, span(&shape, rg.names[k]).1).to_vec();
        let (kp, low, op, by) = (g("keep"), g("low"), g("op"), g("by"));
        let mut new = cs("(");
        new.extend_from_slice(&lhs);
        new.extend(cs(" & "));
        new.extend_from_slice(&kp);
        new.extend(cs(") | ("));
        new.extend_from_slice(&t);
        new.push(' ');
        new.extend_from_slice(&op);
        new.push(' ');
        new.extend_from_slice(&by);
        new.push(')');
        let ind = slice(&clean, span(&hit, n("ind")).0, span(&hit, n("ind")).1);
        let mut text = slice(source, 0, span(&hit, 0).0).to_vec();
        text.extend_from_slice(ind);
        text.extend_from_slice(&t);
        text.extend(cs(" = "));
        text.extend_from_slice(&value);
        text.extend(cs(" & "));
        text.extend_from_slice(&low);
        text.extend(cs(";\n"));
        text.extend_from_slice(slice(source, span(&hit, n("lhs")).0 - ind.len(), span(&hit, n("rhs")).0));
        text.extend_from_slice(&rhs[..shape[0].unwrap()]);
        text.extend(new);
        text.extend_from_slice(&rhs[shape[1].unwrap()..]);
        text.extend_from_slice(slice_from(source, span(&hit, n("rhs")).1));
        result.push((FAMILY.to_string(), text));
    }
    result.extend(inline(source, &clean, opening, end));
    result.truncate(LIMIT);
    result
}

/// `_inline`: `*p = (*p & 0xF8) | ((*p & 7) - 1);` with the read written inline.
fn inline(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<(String, Text)> {
    if clean.windows(LOCAL.len()).any(|w| w.iter().copied().eq(LOCAL.chars())) {
        return vec![];
    }
    let stmt = re_m(r"^(?P<ind>[ \t]*)(?P<lhs>[^;=\n]+?)\s*=(?!=)\s*(?P<rhs>[^;\n]+);");
    let (gi, gl, gr) = (stmt.names["ind"], stmt.names["lhs"], stmt.names["rhs"]);
    let region = slice(clean, opening, end);
    let kind_rx = re(r"\b(u8|u16|u32|s8|s16|s32)\s*\*");
    let cast_rx = re(r"\(\s*(?:u8|u16|u32|s8|s16|s32)\s*\)\s*");
    for hit in finditer(&stmt, region, 0, region.len()) {
        let (rs, re_) = span(&hit, gr);
        let (start, stop) = (opening + rs, opening + re_);
        let lhs = strip(slice(source, opening + span(&hit, gl).0, opening + span(&hit, gl).1)).to_vec();
        let Some(kind) = kind_rx.search(&lhs, 0) else { continue };
        let lhs_s: String = lhs.iter().collect();
        if lhs_s.contains("++") || !lhs_s.contains('(') {
            continue;
        }
        let rhs = slice(source, start, stop);
        let head: Text = cast_rx.match_at(rhs, 0).map_or(vec![], |c| rhs[..c[1].unwrap()].to_vec());
        let mut body = strip(&rhs[head.len()..]).to_vec();
        while whole(&body) {
            body = strip(&body[1..body.len() - 1]).to_vec();
        }
        let Some(parts) = split(&body) else { continue };
        for (keep_side, step_side) in [(&parts.0, &parts.1), (&parts.1, &parts.0)] {
            let (Some(keep), Some(step)) = (binary(keep_side, "&"), binary(step_side, "-+")) else { continue };
            if !full(K, &keep.2) || !full(K, &step.2) {
                continue;
            }
            let Some(field) = binary(&step.0, "&") else { continue };
            if !full(K, &field.2) || bare(&keep.0) != bare(&lhs) || bare(&field.0) != bare(&lhs) {
                continue;
            }
            let ind = group_of(&hit, gi, region);
            let line = opening + hit.first().copied().flatten().unwrap();
            let mut new = ind.clone();
            new.extend(cs(LOCAL));
            new.extend(cs(" = "));
            new.extend_from_slice(&lhs);
            new.extend(cs(" & "));
            new.extend_from_slice(&field.2);
            new.extend(cs(";\n"));
            new.extend_from_slice(&ind);
            new.extend_from_slice(&lhs);
            new.extend(cs(" = "));
            new.extend_from_slice(&head);
            new.extend(cs("(("));
            new.extend_from_slice(&lhs);
            new.extend(cs(" & "));
            new.extend_from_slice(&keep.2);
            new.extend(cs(") | ("));
            new.extend(cs(LOCAL));
            new.push(' ');
            new.push(step.1);
            new.push(' ');
            new.extend_from_slice(&step.2);
            new.extend(cs("));"));
            let mut text = slice(source, 0, line).to_vec();
            text.extend(new);
            text.extend_from_slice(slice_from(source, stop + 1));
            let mut out = slice(&text, 0, opening + 1).to_vec();
            out.extend(cs("\n    "));
            out.extend_from_slice(&slice(&lhs, kind[2].unwrap(), kind[3].unwrap()).to_vec());
            out.push(' ');
            out.extend(cs(LOCAL));
            out.push(';');
            out.extend_from_slice(slice_from(&text, opening + 1));
            return vec![(FAMILY.to_string(), out)];
        }
    }
    vec![]
}

fn group_of(m: &[Option<usize>], k: usize, t: &[char]) -> Text {
    let (a, b) = span(m, k);
    t[a..b].to_vec()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "low_field_step.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
