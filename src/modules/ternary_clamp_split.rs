//! ternary_clamp_split.py: a clamp `v = (v < n) ? v : 0;` as a copy and a guarded default (`t = v; if (v >= n) t = 0;`).
//! Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, negate, re, re_m, slice, slice_from};
use super::wave3_m_util::{find_ch, grp, span, strip, sub};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "ternary_clamp_split";
const I: &str = r"[A-Za-z_]\w*";
const LITERAL: &str = r"-?(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";
const TYPE: &str = r"(?:(?:unsigned|signed|const|register|volatile|static|short|long|int|char)\s+)*[A-Za-z_]\w*";

fn word(name: &str) -> String {
    format!(r"\b{name}\b")
}

fn free_name(text: &[char], base: &str) -> Option<String> {
    for suffix in ["", "_2", "_3", "_4"] {
        if re(&word(&format!("{base}{suffix}"))).search(text, 0).is_none() {
            return Some(format!("{base}{suffix}"));
        }
    }
    None
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return vec![] };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    let shape = re_m(&format!(
        r"(?m)^(?P<ind>[ \t]*)(?P<v>{I})\s*=\s*\(?(?P<c>[^;?\n]+?)\)?\s*\?\s*(?P<a>{LITERAL}|{I})\s*:\s*(?P<b>{LITERAL}|{I})\s*;[ \t]*\n"
    ));
    let mut result = vec![];
    for hit in finditer(&shape, &clean, opening, end) {
        let (ind, v, cond, a, b) = (
            grp(&clean, &hit, 1).unwrap(),
            grp(&clean, &hit, 2).unwrap(),
            strip(grp(&clean, &hit, 3).unwrap()),
            grp(&clean, &hit, 4).unwrap(),
            grp(&clean, &hit, 5).unwrap(),
        );
        let (a_is_v, b_is_v) = (a == v, b == v);
        if !(a_is_v || b_is_v) || a == b {
            continue;
        }
        let vs = st(v);
        if re(&word(&vs)).search(cond, 0).is_none() {
            continue;
        }
        if re(&format!(r"{I}\s*\(|\+\+|--|[^=!<>]=[^=]")).search(cond, 0).is_some() {
            continue;
        }
        let (hs, he) = span(&hit, 0);
        let before = slice(&clean, opening, hs);
        let depth = before.iter().filter(|&&c| c == '{').count() as i64 - before.iter().filter(|&&c| c == '}').count() as i64;
        if depth != 1 {
            continue;
        }
        let tail = slice(&clean, he, end);
        if re(&word(&vs)).search(tail, 0).is_none() {
            continue;
        }
        if re(&format!(
            r"(?:(?&)\s*{vs}\b)|(?:\b{vs}\s*(?:=(?!=)|\+\+|--|[-+*/%&|^]=|<<=|>>=))|(?:(?:\+\+|--)\s*{vs}\b)"
        ))
        .search(tail, 0)
        .is_some()
        {
            continue;
        }
        let Some(decl) = re_m(&format!(
            r"(?m)^(?P<ind>[ \t]*)(?P<type>{TYPE})\s+(?P<names>[^;(){{}}\n]*\b{vs}\b[^;(){{}}\n]*);[ \t]*\n"
        ))
        .search(before, 0) else {
            continue;
        };
        let names = grp(before, &decl, 3).unwrap();
        if re(r"[*\[=]").search(names, 0).is_some()
            && re(&format!(r"[*\[=][^,]*\b{vs}\b|\b{vs}\b\s*[\[=]")).search(names, 0).is_some()
        {
            continue;
        }
        let dtype = grp(before, &decl, 2).unwrap();
        if re(r"\b(?:float|double|f32|f64|void)\b").search(dtype, 0).is_some() {
            continue;
        }
        let Some(new) = free_name(&clean, &format!("{vs}_clamped")) else { continue };
        let default = if a_is_v { b } else { a };
        let guard: Text = if a_is_v {
            match negate(cond) {
                Some(g) if !g.is_empty() => g,
                _ => cs(&format!("!({})", st(cond))),
            }
        } else {
            cond.to_vec()
        };
        let form = format!(
            "{i}{new} = {vs};\n{i}if ({g}) {{\n{i}    {new} = {d};\n{i}}}\n",
            i = st(ind),
            g = st(&guard),
            d = st(default)
        );
        let rest = sub(&re(&word(&vs)), &cs(&new), slice(source, he, end), 0);
        let decl_end = decl[1].unwrap();
        let mut text: Text = slice(source, 0, opening + decl_end).to_vec();
        text.extend(cs(&format!("{}{} {new};\n", st(grp(before, &decl, 1).unwrap()), st(dtype))));
        text.extend_from_slice(slice(source, opening + decl_end, hs));
        text.extend(cs(&form));
        text.extend(rest);
        text.extend_from_slice(slice_from(source, end));
        result.push((cs(FAMILY), text));
    }
    result.truncate(1);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ternary_clamp_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
