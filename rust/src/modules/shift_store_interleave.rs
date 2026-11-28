//! shift_store_interleave.py: two `field = value; field <<= k;` pairs rewritten so both stores of each halfword survive.
use super::csource::{blank, find};
use super::{cs, escape, rx};
use crate::pyre::Regex;

const FAMILY: &str = "shift_store_interleave";
const LV: &str = r"(?:[A-Za-z_]\w*(?:(?:->|\.)\w+|\[[^][;\n]*\])+)";

fn pair_rx() -> Regex {
    rx(&[&cs(&format!(
        r"(?P<l1>{LV})\s*=\s*(?P<e1>[^;=\n{{}}]+);(?P<g1>\s*)(?P=l1)\s*(?P<o1><<|\||&|\^)=\s*(?P<k1>\w+);(?P<g2>\s*)(?P<l2>{LV})\s*=\s*(?P<e2>[^;=\n{{}}]+);(?P<g3>\s*)(?P=l2)\s*(?P<o2><<|\||&|\^)=\s*(?P<k2>\w+);"
    ).replace("{{", "{").replace("}}", "}"))], 0)
}

fn m2c_pair_rx() -> Regex {
    let store = format!(r"(?:M2C_FIELD\([^;]*?\)|{LV})");
    let cast = r"(?:\([su]\d+\)\s*)?";
    rx(&[&cs(&format!(
        r"(?P<a>(?P<l1>{store})\s*=\s*{cast}(?P<t1>[A-Za-z_]\w*);)(?P<g1>\s*)(?P<b>(?P=l1)\s*=\s*{cast}\(\s*(?P=t1)\s*<<\s*\w+\s*\);)(?P<mid>(?:\s*[A-Za-z_]\w*\s*=\s*[^;]+;){{0,4}}?)(?P<g2>\s*)(?P<c>(?P<l2>{store})\s*=\s*{cast}(?P<t2>[A-Za-z_]\w*);)"
    ))], 0)
}

fn g<'a>(re: &Regex, t: &'a [char], m: &[Option<usize>], name: &str) -> &'a [char] {
    let n = re.names[name];
    &t[m[2 * n].unwrap()..m[2 * n + 1].unwrap()]
}

fn contains(hay: &[char], needle: &[char]) -> bool {
    needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle)
}

fn strip(t: &[char]) -> &[char] { super::csource::strip(t) }

fn cat(parts: &[&[char]]) -> Vec<char> { parts.iter().flat_map(|p| p.iter().copied()).collect() }

fn paired(re: &Regex, t: &[char], m: &[Option<usize>], names: (&str, &str)) -> Option<Vec<char>> {
    let (l1, l2) = (g(re, t, m, "l1"), g(re, t, m, "l2"));
    if l1 == l2 { return None; }
    for lv in [l1, l2] {
        for e in ["e1", "e2"] {
            if contains(g(re, t, m, e), lv) { return None; }
        }
    }
    let num = rx(&[&cs(r"(?:(?:0[xX][0-9a-fA-F]+|\d+)[uU]?)\Z")], 0);
    for k in ["k1", "k2"] {
        if num.match_at(g(re, t, m, k), 0).is_none() { return None; }
    }
    let (first, second) = (cs(names.0), names.1.chars().collect::<Vec<_>>());
    let (e1, e2) = (strip(g(re, t, m, "e1")), strip(g(re, t, m, "e2")));
    Some(cat(&[
        &first, &cs(" = "), e1, &cs("; "), l1, &cs(" = "), &first, &cs("; "), &second, &cs(" = "), e2, &cs("; "), l2, &cs(" = "), &second, &cs("; "),
        l1, &cs(" = "), &first, &cs(" "), g(re, t, m, "o1"), &cs(" "), g(re, t, m, "k1"), &cs("; "),
        l2, &cs(" = "), &second, &cs(" "), g(re, t, m, "o2"), &cs(" "), g(re, t, m, "k2"), &cs(";"),
    ]))
}

fn word_in(t: &[char], n: &str) -> bool {
    rx(&[&cs(r"\b"), &escape(&cs(n)), &cs(r"\b")], 0).search(t, 0).is_some()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some(span) = find(source, name) else { return vec![] };
    let brace: isize = (span.0..source.len()).find(|&i| source[i] == '{').map_or(-1, |i| i as isize);
    let clean = blank(source);
    let mut out = vec![];
    let names = ("repair_pair_a", "repair_pair_b");
    let re = pair_rx();
    let sites: Vec<(usize, usize, Vec<char>)> = re.find_all(source).iter()
        .filter(|m| clean[m[0].unwrap()] != ' ')
        .filter_map(|m| paired(&re, source, m, names).map(|t| (m[0].unwrap(), m[1].unwrap(), t)))
        .collect();
    if !sites.is_empty() && !(word_in(source, names.0) || word_in(source, names.1)) {
        let sets: Vec<&[(usize, usize, Vec<char>)]> = if sites.len() == 1 { vec![&sites[..]] } else { vec![&sites[..], &sites[..1]] };
        for chosen in sets {
            let mut child = source.to_vec();
            for (s, e, t) in chosen.iter().rev() {
                child = cat(&[&child[..*s], t, &child[*e..]]);
            }
            let at = ((brace + 1) as usize).min(child.len());
            let decl = cs(&format!("\n    int {};\n    int {};", names.0, names.1));
            child = cat(&[&child[..at], &decl, &child[at..]]);
            out.push((FAMILY.to_string(), child));
        }
    }
    let re2 = m2c_pair_rx();
    let moved = re2.find_all(source);
    let sets: Vec<&[Vec<Option<usize>>]> = if moved.len() > 1 { vec![&moved[..], &moved[..1]] } else if !moved.is_empty() { vec![&moved[..]] } else { vec![] };
    for chosen in sets {
        let mut child = source.to_vec();
        for m in chosen.iter().rev() {
            let mid = g(&re2, source, m, "mid");
            let lead = mid.iter().take_while(|c| crate::scan::py_isspace(**c)).count();
            let g2 = g(&re2, source, m, "g2");
            let t = cat(&[g(&re2, source, m, "a"), g(&re2, source, m, "g1"), &mid[lead..], g2, g(&re2, source, m, "c"), g2, g(&re2, source, m, "b")]);
            child = cat(&[&child[..m[0].unwrap()], &t, &child[m[1].unwrap()..]]);
        }
        if child != source {
            out.push((FAMILY.to_string(), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shift_store_interleave.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
