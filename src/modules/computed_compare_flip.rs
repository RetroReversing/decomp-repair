//! computed_compare_flip.py: a comparison between a computed value and a load written the other way round, and
//! `x += v` as `x = v + x`.
use super::csource::{strip, sub};
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, re, Edit};
use super::cs;

const COMPARE: &str = "computed_compare_flip";
const ADD: &str = "compound_value_first";
type S = Vec<char>;

fn flip(op: &[char]) -> &'static str {
    match op.iter().collect::<String>().as_str() {
        "<" => ">",
        ">" => "<",
        "<=" => ">=",
        ">=" => "<=",
        "==" => "==",
        _ => "!=",
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = &part.clean[part.opening..part.end];
    let load = format!(r"{IDENT}(?:\s*\[\s*(?:{NUMBER}|{IDENT})\s*\]|\s*->\s*{IDENT})");
    let computed = format!(r"{IDENT}\s*[-+]\s*{NUMBER}");
    let cast = format!(r"\(\s*[su](?:8|16)\s*\)\s*(?:{IDENT}\b(?!\s*[\[(.-])|\(\s*{IDENT}\s*[-+]\s*{NUMBER}\s*\))");
    let field = format!(
        r"M2C_FIELD\(\s*{IDENT}\s*,\s*{IDENT}\s*\*\s*,\s*{NUMBER}\s*\)|\*\s*\(\s*{IDENT}\s*\*\s*\)\s*(?:{IDENT}|\(\s*\(\s*{IDENT}\s*\*\s*\)\s*{IDENT}\s*\+\s*{NUMBER}\s*\))"
    );
    let order = r"(<=|>=|==|!=|<|>)";
    let edge = r"(?<=[(&|])\s*";
    let close = r"(?=\s*(?:\)|&&|\|\|))";
    let comparisons = [
        re(&format!(r"{edge}({computed})\s*{order}\s*({load}){close}")),
        re(&format!(r"{edge}({load})\s*{order}\s*({computed}){close}")),
        re(&format!(r"{edge}({cast})\s*{order}\s*({load}|{field}){close}")),
        re(&format!(r"{edge}({load}|{field})\s*{order}\s*({cast}){close}")),
    ];
    let compound = re(&format!(r"(?<=[;{{}}])\s*({load}|\*\s*{IDENT})\s*\+=\s*([^;{{}}]+);"));
    let at = part.opening;
    let mut out: Vec<(S, S)> = vec![];
    let emit = |out: &mut Vec<(S, S)>, family: &str, groups: &[Vec<Edit>]| {
        for edits in groups.iter().take(6) {
            let text = edit(source, edits);
            if !out.iter().any(|(f, t)| *f == cs(family) && *t == text) {
                out.push((cs(family), text));
            }
        }
        if groups.len() > 1 {
            let all: Vec<Edit> = groups.iter().flatten().cloned().collect();
            let text = edit(source, &all);
            if !out.iter().any(|(f, t)| *f == cs(family) && *t == text) {
                out.push((cs(family), text));
            }
        }
    };
    let mut flips: Vec<Vec<Edit>> = vec![];
    for pattern in &comparisons {
        for hit in finditer(pattern, body, 0, usize::MAX) {
            let (a0, a1, op, b0, b1) = (hit[2].unwrap(), hit[3].unwrap(), &body[hit[4].unwrap()..hit[5].unwrap()], hit[6].unwrap(), hit[7].unwrap());
            let mut rep: S = source[at + b0..at + b1].to_vec();
            rep.extend(cs(&format!(" {} ", flip(op))));
            rep.extend(&source[at + a0..at + a1]);
            flips.push(vec![(at + a0, at + b1, rep)]);
        }
    }
    emit(&mut out, COMPARE, &flips);
    let mut sums: Vec<Vec<Edit>> = vec![];
    let skip = re(&format!(
        r"\+\+|--|(?<![=!<>])=(?!=)|\b(?!(?:s8|u8|s16|u16|s32|u32|f32|int|short|char|float)\b){IDENT}\s*\("
    ));
    let parens = re(r"\([^()]*(?:\([^()]*\))*[^()]*\)");
    let operator = re(r"[-+*/%<>&|^?:]\s");
    for hit in finditer(&compound, body, 0, usize::MAX) {
        let value: S = strip(&body[hit[4].unwrap()..hit[5].unwrap()]).to_vec();
        if skip.search(&value, 0).is_some() {
            continue;
        }
        let (l0, l1, v0, v1) = (hit[2].unwrap(), hit[3].unwrap(), hit[4].unwrap(), hit[5].unwrap());
        let target: S = source[at + l0..at + l1].to_vec();
        let mut written: S = strip(&source[at + v0..at + v1]).to_vec();
        let mut stripped = sub(&parens, &value, &[]);
        stripped.push(' ');
        if operator.search(&stripped, 0).is_some() {
            let mut w = cs("(");
            w.extend(&written);
            w.push(')');
            written = w;
        }
        let mut rep = target.clone();
        rep.extend(cs(" = "));
        rep.extend(&written);
        rep.extend(cs(" + "));
        rep.extend(&target);
        rep.push(';');
        sums.push(vec![(at + l0, at + hit[1].unwrap(), rep)]);
    }
    emit(&mut out, ADD, &sums);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "computed_compare_flip.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
