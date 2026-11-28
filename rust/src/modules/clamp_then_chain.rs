//! clamp_then_chain.py: a clamp `if (v >= K) x = C; else x = v;` whose constant arm also writes the dead value
//! (`x = v = C`). Complete for every argument.
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, re, slice, slice_from, Edit};
use super::wave3_m_util::{fullmatch, grp, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "clamp_then_chain";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";

fn arm() -> &'static str {
    r"(?:\{\s*([^{};]+;)\s*\}|([^{};]+;))"
}

fn full(p: &str, t: &[char]) -> bool {
    fullmatch(&[&cs(p)], 0, t).is_some()
}

fn assign(text: &[char]) -> Option<(Text, Text)> {
    let hit = fullmatch(&[&cs(&format!(r"\s*({IDENT})\s*=\s*([^=;][^;]*);\s*$"))], 0, text)?;
    Some((grp(text, &hit, 1).unwrap().to_vec(), strip(grp(text, &hit, 2).unwrap()).to_vec()))
}

fn dead_after(body: &[char], start: usize, var: &[char]) -> bool {
    let v: String = escape(var).iter().collect();
    let tail = slice_from(body, start);
    let Some(hit) = re(&format!(r"\b{v}\b")).search(tail, 0) else { return true };
    let rest = &body[start + hit[1].unwrap()..];
    let before = super::wave3_m_util::rstrip(&body[..start + hit[0].unwrap()]);
    re(r"\s*=(?!=)").match_at(rest, 0).is_some()
        && !(before.ends_with(&['.']) || before.ends_with(&['-', '>']))
        && re(r"[-+*/%&|^<>!]$").search(before, 0).is_none()
}

fn arm_text<'a>(text: &'a [char], hit: &[Option<usize>], a: usize, b: usize) -> &'a [char] {
    grp(text, &hit.to_vec(), a).or_else(|| grp(text, &hit.to_vec(), b)).unwrap()
}

fn sites(part: &View) -> Vec<Edit> {
    let body = &part.clean;
    let (lo, hi) = (part.opening, part.end);
    let if_else = re(&format!(r"\bif\s*\(([^;{{}}]*)\)\s*{}\s*else\s*{}", arm(), arm()));
    let copy_form = re(&format!(
        r"({IDENT})\s*=\s*({IDENT})\s*;\s*if\s*\(([^;{{}}]*)\)\s*(?:\{{\s*([^{{}};]+;)\s*\}}|([^{{}};]+;))(?!\s*else\b)"
    ));
    let mut out: Vec<Edit> = vec![];
    let s = |t: &[char]| -> String { t.iter().collect() };
    for hit in finditer(&if_else, body, lo, hi) {
        let Some(then) = assign(arm_text(body, &hit, 2, 3)) else { continue };
        let Some(other) = assign(arm_text(body, &hit, 4, 5)) else { continue };
        if then.0 != other.0 {
            continue;
        }
        let (x, konst) = then;
        let var = other.1;
        if !full(NUMBER, &konst) || !full(IDENT, &var) || var == x {
            continue;
        }
        let cond = grp(body, &hit, 1).unwrap();
        let vr: String = escape(&var).iter().collect();
        if re(&format!(r"\b{vr}\b")).search(cond, 0).is_none() || !dead_after(body, hit[1].unwrap(), &var) {
            continue;
        }
        out.push((
            hit[0].unwrap(),
            hit[1].unwrap(),
            cs(&format!("if ({}) {} = {} = {}; else {} = {};", s(strip(cond)), s(&x), s(&var), s(&konst), s(&x), s(&var))),
        ));
    }
    for hit in finditer(&copy_form, body, lo, hi) {
        let Some(then) = assign(arm_text(body, &hit, 4, 5)) else { continue };
        let (x, var) = (grp(body, &hit, 1).unwrap(), grp(body, &hit, 2).unwrap());
        if then.0 != x || !full(NUMBER, &then.1) || var == x {
            continue;
        }
        let cond = grp(body, &hit, 3).unwrap();
        let vr: String = escape(var).iter().collect();
        if re(&format!(r"\b{vr}\b")).search(cond, 0).is_none() || !dead_after(body, hit[1].unwrap(), var) {
            continue;
        }
        out.push((
            hit[0].unwrap(),
            hit[1].unwrap(),
            cs(&format!("if ({}) {} = {} = {}; else {} = {};", s(strip(cond)), s(x), s(var), s(&then.1), s(x), s(var))),
        ));
    }
    out.sort();
    out.dedup();
    let _ = slice;
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let sites = sites(&part);
    let mut groups: Vec<Vec<Edit>> = sites.iter().map(|s| vec![s.clone()]).collect();
    if sites.len() > 1 {
        groups.push(sites.clone());
    }
    let mut out: Vec<(String, Text)> = vec![];
    for group in groups {
        let text = edit(source, &group);
        let item = (FAMILY.to_string(), text.clone());
        if text != source && !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "clamp_then_chain.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
