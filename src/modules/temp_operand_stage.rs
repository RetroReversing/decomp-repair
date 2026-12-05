//! temp_operand_stage.py: a temporary that holds `w & M` for one use, written to hold `w` with the mask moved into that
//! use (`A = (B & K); D = A OP E;` becomes `A = B; D = ((A & K)) OP E;`), when `A` is not read again before it is next
//! assigned.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, span};

const FAMILY: &str = "temp_operand_stage";
const LIMIT: usize = 8;
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";

type Text = Vec<char>;

/// `_read_before_set(clean, name, start, end)`: `name` is read after `start` before it is next assigned (or before `end`).
fn read_before_set(clean: &[char], name: &[char], start: usize, end: usize) -> bool {
    let n: String = super::escape(name).iter().collect();
    let region = slice(clean, start, end);
    let Some(hit) = re(&format!(r"(?<![\w.>]){n}\b")).search(region, 0) else { return false };
    let after = slice(clean, start + hit[1].unwrap(), start + hit[1].unwrap() + 3);
    re(r"\s*=(?!=)").match_at(after, 0).is_none()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let pair = re(&format!(
        r"(({IDENT})\s*=\s*\(?\s*({IDENT})\s*&\s*({NUM})\s*\)?\s*;)(\s*)(({IDENT})\s*=\s*\2\s*([-+|^&*]|<<|>>)\s*([^;{{}}]+);)"
    ));
    let mut out = vec![];
    for hit in finditer(&pair, clean, part.opening + 1, part.end) {
        let (a, b, d, e) = (group(clean, &hit, 2), group(clean, &hit, 3), group(clean, &hit, 7), group(clean, &hit, 9));
        let an: String = super::escape(a).iter().collect();
        if a == b || a == d || re(&format!(r"\b{an}\b")).search(e, 0).is_some() {
            continue;
        }
        if read_before_set(clean, a, hit[1].unwrap(), part.end) {
            continue;
        }
        let (fs, fe) = span(&hit, 1);
        let (ss, se) = span(&hit, 6);
        let (es, ee) = span(&hit, 9);
        let mut first: Text = a.to_vec();
        first.extend(" = ".chars());
        first.extend_from_slice(b);
        first.push(';');
        let mut second: Text = d.to_vec();
        second.extend(" = ((".chars());
        second.extend_from_slice(a);
        second.extend(" & ".chars());
        second.extend_from_slice(group(clean, &hit, 4));
        second.extend(")) ".chars());
        second.extend_from_slice(group(clean, &hit, 8));
        second.push(' ');
        second.extend_from_slice(&source[es..ee]);
        second.push(';');
        out.push((FAMILY.to_string(), edit(source, &[(fs, fe, first), (ss, se, second)])));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "temp_operand_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
