//! shared_global_round.py: one global rounded up twice, written as the buffer's own variable holding it first.
//!
//! `None` (keep the Python): an offset `int(text, 0)` rejects (a decimal with a leading zero) or one that does not fit an `i128`.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, py_int, re, re_m, span};

type Text = Vec<char>;
const FAMILY: &str = "shared_global_round";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `int(text, 0)` for `0x...` or decimal digits (`None`: Python raises or the value is huge).
fn int0(t: &[char]) -> Option<i128> {
    if !t.iter().all(|c| c.is_ascii()) {
        return None;
    }
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(t, 16);
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    py_int(t, 10)
}

fn round_re() -> String {
    format!(r"([ \t]*)({IDENT}) = \(\(u32\) \(({IDENT}) \+ ({NUMBER})\) >> ({NUMBER})\) (\* {NUMBER}|<< {NUMBER});\n")
}

/// `variants(source, name)`: at most four children.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let (clean, low, high) = (&part.clean, part.opening, part.end);
    let pair = re_m(&format!("^{}{}", round_re(), round_re()));
    let mut outside = clean[..low].to_vec();
    outside.extend_from_slice(&clean[high.min(clean.len())..]);
    let mut out: Vec<(String, Text)> = vec![];
    for hit in finditer(&pair, clean, low, high) {
        // group k of round t (t = 1, 2): 6 * (t - 1) + k
        let g = |t: usize, k: usize| group(clean, &hit, 6 * (t - 1) + k);
        let shared = g(1, 3);
        let (first, second) = (g(1, 2), g(2, 2));
        if shared != g(2, 3) || first == second || shared == first || shared == second || g(1, 5) != g(2, 5) || g(1, 6) != g(2, 6) {
            continue;
        }
        let ext = re(&format!(r"\bextern\b[^;()\[\]]*\b{}\s*;", shared.iter().collect::<String>()));
        if ext.search(&outside, 0).is_none() {
            continue;
        }
        let (k1, k2) = (int0(g(1, 4))?, int0(g(2, 4))?);
        let (small, large) = if k1 <= k2 { (1, 2) } else { (2, 1) };
        let buffer = g(small, 2).to_vec();
        let indent = g(1, 1).to_vec();
        let line = |t: usize| {
            let mut s = indent.clone();
            s.extend_from_slice(g(t, 2));
            s.extend(chars(" = ((u32) ("));
            s.extend_from_slice(&buffer);
            s.extend(chars(" + "));
            s.extend_from_slice(g(t, 4));
            s.extend(chars(") >> "));
            s.extend_from_slice(g(t, 5));
            s.extend(chars(") "));
            s.extend_from_slice(g(t, 6));
            s.extend(chars(";\n"));
            s
        };
        let mut text = indent.clone();
        text.extend_from_slice(&buffer);
        text.extend(chars(" = "));
        text.extend_from_slice(shared);
        text.extend(chars(";\n"));
        text.extend(line(large));
        text.extend(line(small));
        let (s0, e0) = span(&hit, 0);
        out.push((FAMILY.to_string(), edit(source, &[(s0, e0, text)])));
    }
    out.truncate(4);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_global_round.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
