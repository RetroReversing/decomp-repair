//! comma_decrement_test.py: m2c's `t = X; n = t - 1; if ((t < 0) || (X = n, (n < 0)))` back as
//! `if ((X < 0) || (--X < 0))`.
use super::csource::sub;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, contains, finditer, group, lstrip, re, re_m, rstrip, slice, span};
use super::{cs, escape};

const FAMILY: &str = "comma_decrement_test";
const LIMIT: usize = 8;

type Text = Vec<char>;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `_spaced(text)`: a regex of `text` that ignores how it is spaced.
fn spaced(text: &[char]) -> String {
    let tokens = re(r"\w+|[^\w\s]").find_all(text);
    tokens.iter().map(|m| escape(group(text, m, 0)).iter().collect::<String>()).collect::<Vec<_>>().join(r"\s*")
}

/// `_site`: the span of the condition inside the `if (...)` and its captured pieces.
fn site(clean: &[char], hit: &[Option<usize>], n: &std::collections::HashMap<String, usize>) -> Option<(usize, usize, Vec<Text>)> {
    let from = span(hit, 0).1;
    let start = from + clean[from..].iter().position(|&c| c == '(')?;
    let stop = close_paren(clean, start)?;
    let (old, new) = (group(clean, hit, n["old"]), group(clean, hit, n["new"]));
    let lv = strip(group(clean, hit, n["lv"]));
    let unsafe_rx = re(&format!(r"\+\+|--|\b(?!M2C_FIELD\b){IDENT}\s*\("));
    if old == new || unsafe_rx.search(lv, 0).is_some() || re(r"\*|->|\.|\[|M2C_FIELD").search(lv, 0).is_none() {
        return None;
    }
    let (o, w): (String, String) = (old.iter().collect(), new.iter().collect());
    let pattern = format!(
        r"(?:\s*\(?\s*{o}\s*(?P<op1>[<>]=?|[!=]=)\s*(?P<k1>-?\w+)\s*\)?\s*(?P<join>\|\||&&)\s*\(\s*{lv}\s*=\s*{w}\s*,\s*\(?\s*{w}\s*(?P<op2>[<>]=?|[!=]=)\s*(?P<k2>-?\w+)\s*\)?\s*\)\s*)\Z",
        lv = spaced(lv)
    );
    let rx = re(&pattern);
    let inner = slice(clean, start + 1, stop - 1);
    let m = rx.match_at(inner, 0)?;
    let pieces = ["op1", "k1", "join", "op2", "k2"].iter().map(|g| group(inner, &m, rx.names[*g]).to_vec()).collect();
    Some((start + 1, stop - 1, pieces))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    if !contains(part.body(), "||") && !contains(part.body(), "&&") {
        return vec![];
    }
    let clean = &part.clean;
    let stage = re_m(&format!(
        r"^([ \t]*)(?P<old>{IDENT})\s*=(?!=)\s*(?P<lv>[^;{{}}=]+?)\s*;\s*(?P<new>{IDENT})\s*=(?!=)\s*(?P=old)\s*(?P<sign>[-+])\s*1\s*;\s*(?=if\s*\()"
    ));
    let n = stage.names.clone();
    let mut out = vec![];
    for hit in finditer(&stage, clean, part.opening, part.end) {
        let Some((start, stop, p)) = site(clean, &hit, &n) else { continue };
        let (old, new) = (group(clean, &hit, n["old"]), group(clean, &hit, n["new"]));
        let hs = span(&hit, 0).0;
        let mut elsewhere = slice(clean, part.opening, hs).to_vec();
        elsewhere.extend_from_slice(slice(clean, stop, part.end));
        let (o, w): (String, String) = (old.iter().collect(), new.iter().collect());
        let decl = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t]*?[ \t*](?:{o}|{w})[ \t]*;"));
        let elsewhere = sub(&decl, &elsewhere, &[]);
        if re(&format!(r"\b(?:{o}|{w})\b")).search(&elsewhere, 0).is_some() {
            continue;
        }
        let (ls, le) = span(&hit, n["lv"]);
        let lv = strip(&source[ls..le]);
        let step = if group(clean, &hit, n["sign"]) == ['-'] { "--" } else { "++" };
        let mut condition = cs("(");
        for piece in [lv, &cs(" "), &p[0], &cs(" "), &p[1], &cs(") "), &p[2], &cs(&format!(" ({step}")), lv, &cs(" "), &p[3], &cs(" "), &p[4], &cs(")")] {
            condition.extend_from_slice(piece);
        }
        out.push((cs(FAMILY), edit(source, &[(span(&hit, n["old"]).0, span(&hit, 0).1, vec![]), (start, stop, condition)])));
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "comma_decrement_test.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
