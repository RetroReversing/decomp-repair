//! store_address_repairs.py: stage a scalar store's byte address in a pointer temporary. Complete for every argument
//! (`variants` is only called with a string `arch`).
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, re, slice};
use super::register_repairs::unwrap;
use super::wave3_m_util::{fullmatch, grp, strip};
use super::cs;

type Text = Vec<char>;

const IDENT: &str = r"[A-Za-z_]\w*";
const SCALAR: &str = r"(?:[su](?:8|16|32)|char|short|int|unsigned\s+(?:char|short|int))";
const NUMBER: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";

/// `split_sum(text)`: the two sides of the first `+` outside parentheses and brackets, stripped.
pub fn split_sum(text: &[char]) -> Option<(Text, Text)> {
    let mut depth: i64 = 0;
    for (pos, &t) in text.iter().enumerate() {
        depth += (t == '(' || t == '[') as i64 - (t == ')' || t == ']') as i64;
        if t == '+' && depth == 0 {
            return Some((strip(&text[..pos]).to_vec(), strip(&text[pos + 1..]).to_vec()));
        }
    }
    None
}

fn full(p: &str, t: &[char]) -> bool {
    fullmatch(&[&cs(p)], 0, t).is_some()
}

/// `variants(source, name, arch)`: the staged-address candidates (at most four).
pub fn variants(source: &[char], name: &[char], arch: &[char]) -> Vec<Text> {
    let arch: String = arch.iter().collect();
    if !["mips", "ppc", "x86", "arm", "thumb"].contains(&arch.as_str()) {
        return vec![];
    }
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0);
    let Some(opening) = opening else { return vec![] };
    if re(r"\bvolatile\b").search(&clean, 0).is_some() || slice(&clean, opening, span.1).contains(&'#') {
        return vec![];
    }
    let body = slice(&clean, opening + 1, span.1 - 1).to_vec();
    let fresh = "__repair_store_address";
    if re(&format!(r"\b{fresh}\b")).search(&clean, 0).is_some() {
        return vec![];
    }
    let store = re(&format!(r"(?:^|(?<=[;{{}}]))\s*(?P<lhs>\*[^;{{}}]+?)\s*=(?!=)\s*(?P<rhs>{IDENT}|{NUMBER})\s*;"));
    let castre = re(&format!(r"\(\s*({SCALAR})\s*\*\s*\)"));
    let bytecastre = re(r"\(\s*(?:char|u8|s8|unsigned\s+char)\s*\*\s*\)");
    let mut result: Vec<Text> = vec![];
    for hit in finditer(&store, &body, 0, body.len()) {
        let lhs = unwrap(&grp(&body, &hit, 1).unwrap()[1..]);
        let Some(cast) = castre.match_at(&lhs, 0) else { continue };
        let address = unwrap(&lhs[cast[1].unwrap()..]);
        let Some(outer) = split_sum(&address) else { continue };
        if !full(NUMBER, &outer.1) {
            continue;
        }
        let first = unwrap(&outer.0);
        let Some(bytecast) = bytecastre.match_at(&first, 0) else { continue };
        let term = first;
        let Some((left, right)) = split_sum(&unwrap(&term[bytecast[1].unwrap()..])) else { continue };
        let (base, index) = if full(IDENT, &right) {
            (right, left)
        } else if full(IDENT, &left) {
            (left, right)
        } else {
            continue;
        };
        if re(r"[\[\]*]").search(&index, 0).is_none()
            || re(&format!(r"\+\+|--|[=,?:;{{}}]|\b{IDENT}\s*\(")).search(&index, 0).is_some()
        {
            continue;
        }
        let ty = grp(&lhs, &cast, 1).unwrap();
        let rhs = grp(&body, &hit, 2).unwrap();
        let mut rep = String::new();
        let join = |v: &[char]| v.iter().collect::<String>();
        rep.push_str(&format!("{{ char *{fresh} = (char *){}; {fresh} += {}; ", join(&base), join(&index)));
        rep.push_str(&format!("*({} *)({fresh} + {}) = {}; }}", join(ty), join(&outer.1), join(rhs)));
        let (start, end) = (opening + 1 + hit[2].unwrap(), opening + 1 + hit[1].unwrap());
        let mut cand: Text = source[..start].to_vec();
        cand.extend(rep.chars());
        cand.extend_from_slice(&source[end..]);
        if cand != source && !result.contains(&cand) {
            result.push(cand);
        }
        if result.len() >= 4 {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_address_repairs.variants" => Some(match a[2] {
            "none" => "[]".to_string(),
            _ => list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |t| s(t)),
        }),
        "store_address_repairs.split_sum" => Some(opt(split_sum(&text(a[0])), |(l, r)| tuple(&[s(&l), s(&r)]))),
        _ => None,
    }
}
