//! joined_call_arm_split.py: a call argument chosen by an `if`/`else` into a local, the call written in each arm.
//! `variants(source, name)` agrees with the Python for every argument (no `None`).
use super::csource::{grp, strip};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, re, re_m, rstrip, span};
use super::wave3_m_util::fullmatch;
use super::wave5_l_util::{answer, esc, Text};
use super::cs;

const FAMILY: &str = "joined_call_arm_split";
const LIMIT: usize = 12;
const COMBINED: usize = 3;

type Caps = Vec<Option<usize>>;

fn pick_pattern() -> crate::pyre::Regex {
    re(&format!(
        r"if\s*\(([^{{}};]+?)\)\s*\{{\s*({IDENT})\s*=(?!=)\s*([^;{{}}=]+?)\s*;\s*\}}\s*else\s*\{{\s*\2\s*=(?!=)\s*([^;{{}}=]+?)\s*;\s*\}}\s*((?:{IDENT}\s*=\s*)?{IDENT}\s*\([^;{{}}]*\)\s*;)"
    ))
}

/// `_negated(condition)`.
fn negated(condition: &[char]) -> Text {
    if let Some(m) = fullmatch(&[&cs(r"([^=!<>&|?]+?)\s*(==|!=)\s*([^=!<>&|?]+)")], 0, condition) {
        let mut out = grp(condition, &m, 1).unwrap().to_vec();
        out.push(' ');
        out.extend(cs(if grp(condition, &m, 2).unwrap() == ['='; 2] { "!=" } else { "==" }));
        out.push(' ');
        out.extend_from_slice(grp(condition, &m, 3).unwrap());
        return out;
    }
    let mut out = cs("!(");
    out.extend_from_slice(condition);
    out.push(')');
    out
}

/// `_picks(source, part)`: the picks whose local is named nowhere but in its picks and its declaration.
fn picks(part: &View) -> Vec<Caps> {
    let clean = &part.clean;
    let function = &clean[part.opening..part.end.min(clean.len())];
    let found: Vec<Caps> = finditer(&pick_pattern(), clean, part.opening, part.end)
        .into_iter()
        .filter(|hit| {
            let v = esc(grp(clean, hit, 2).unwrap());
            let call = grp(clean, hit, 5).unwrap();
            let last = rstrip(&clean[..hit[0].unwrap()]).last().copied();
            re(&format!(r"(?<![\w.>]){v}\b")).find_all(call).len() == 1 && last.map_or(true, |c| ";{}".contains(c))
        })
        .collect();
    let mut result = vec![];
    for hit in &found {
        let local = grp(clean, hit, 2).unwrap();
        let l = esc(local);
        let name = re(&format!(r"(?<![\w.>]){l}\b"));
        let declared = re_m(&format!(r"^[ \t]*(?:{IDENT}[\s*]+)+{l}\s*;")).find_all(function).len();
        let inside: usize = found
            .iter()
            .filter(|o| grp(clean, o, 2).unwrap() == local)
            .map(|o| name.find_all(&clean[o[0].unwrap()..o[1].unwrap()]).len())
            .sum();
        if declared == 1 && name.find_all(function).len() == inside + declared {
            result.push(hit.clone());
        }
    }
    result
}

/// `_split(source, hit, negate)`.
fn split(source: &[char], clean: &[char], hit: &Caps, negate: bool) -> Text {
    let (s, e) = span(hit, 1);
    let mut condition = strip(&source[s..e]).to_vec();
    let arm = |k: usize| {
        let (s, e) = span(hit, k);
        strip(&source[s..e]).to_vec()
    };
    let (mut first, mut second) = (arm(3), arm(4));
    if negate {
        condition = negated(&condition);
        std::mem::swap(&mut first, &mut second);
    }
    let (cs_, ce) = span(hit, 5);
    let call = &source[cs_..ce];
    let v = esc(grp(clean, hit, 2).unwrap());
    let at = re(&format!(r"(?<![\w.>]){v}\b")).search(&clean[cs_..ce], 0).unwrap();
    let (a0, a1) = (at[0].unwrap(), at[1].unwrap());
    let arms: Vec<Text> = [first, second]
        .iter()
        .map(|value| {
            let mut t = call[..a0].to_vec();
            t.extend_from_slice(value);
            t.extend_from_slice(&call[a1..]);
            t
        })
        .collect();
    let before = &source[..hit[0].unwrap()];
    let line_start = before.iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let line = &before[line_start..];
    let keep = line.iter().rev().take_while(|&&c| c == ' ' || c == '\t').count();
    let indent = &line[line.len() - keep..];
    let mut out = cs("if (");
    let push = |out: &mut Text, parts: &[&[char]]| {
        for p in parts {
            out.extend_from_slice(p);
        }
    };
    push(&mut out, &[&condition, &cs(")\n"), indent, &cs("{\n"), indent, &cs("  "), &arms[0], &cs("\n"), indent, &cs("}\n"), indent, &cs("else\n")]);
    push(&mut out, &[indent, &cs("{\n"), indent, &cs("  "), &arms[1], &cs("\n"), indent, &cs("}")]);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let found = picks(&part);
    let mut result: Vec<(String, Text)> = vec![];
    let span_of = |h: &Caps| (h[0].unwrap(), h[1].unwrap());
    if found.len() > 1 {
        let n = found.len().min(COMBINED);
        for bits in 0..(1usize << n) {
            let edits: Vec<_> = found
                .iter()
                .take(n)
                .enumerate()
                .map(|(i, h)| {
                    let turn = bits >> (n - 1 - i) & 1 == 1;
                    let (a, b) = span_of(h);
                    (a, b, split(source, &part.clean, h, turn))
                })
                .collect();
            result.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    for h in &found {
        for turn in [false, true] {
            let (a, b) = span_of(h);
            result.push((FAMILY.to_string(), edit(source, &[(a, b, split(source, &part.clean, h, turn))])));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "joined_call_arm_split.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
