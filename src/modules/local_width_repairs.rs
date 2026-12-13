//! local_width_repairs.py: a narrower local when the candidate already casts that value to a narrow type.
use super::csource::{blank, find, find_char};
use super::{cs, escape, rx};

type Text = Vec<char>;

fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn contains(t: &[char], sub: &str) -> bool {
    let s = cs(sub);
    t.windows(s.len()).any(|w| w == &s[..])
}

pub fn variants(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    // clean.find('{', start, end)
    let o = find_char(&clean[..span.1.min(clean.len())], '{', span.0);
    if o < 0 {
        return vec![];
    }
    let opening = o as usize;
    let body = &clean[opening..span.1.min(clean.len()).max(opening)];
    if contains(body, "#") || rx(&[&cs(r"\bvolatile\b")], 0).search(&clean, 0).is_some() {
        return vec![];
    }
    let mut result: Vec<Text> = vec![];
    let ident = r"[A-Za-z_]\w*";
    let decl = rx(&[&cs(&format!(r"(?:^|(?<=[;{{}}]))\s*(s32|u32|int|unsigned\s+int)\s+({ident})\s*;"))], 0);
    let mut pos = 0usize;
    let mut adv = false;
    while let Some(hit) = decl.search_from(body, pos, adv) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        adv = he == hs;
        pos = he;
        let var = g(body, &hit, 2);
        let esc = escape(var);
        if rx(&[&cs(r"(?&)\s*"), &esc, &cs(r"\b")], 0).search(body, 0).is_some() {
            continue;
        }
        let rest = &body[he..];
        let Some(cast) = rx(
            &[&cs(r"\(\s*(s8|u8|char|signed\s+char|unsigned\s+char|s16|u16|short|unsigned\s+short)\s*\)\s*"), &esc, &cs(r"\b")],
            0,
        )
        .search(rest, 0) else {
            continue;
        };
        let n = rx(&[&cs(r"\b(?:s32|u32|int|unsigned\s+int|char|short|[su](?:8|16))\s+"), &esc, &cs(r"\s*[;=,]")], 0).find_all(body).len();
        if n != 1 {
            continue;
        }
        let c1: String = g(rest, &cast, 1).iter().collect();
        let choices: &[&str] = if ["s8", "u8", "char", "signed char", "unsigned char"].contains(&c1.as_str()) {
            &["char", "signed char", "unsigned char"]
        } else {
            &["short", "unsigned short"]
        };
        for typ in choices {
            let (a, b) = (opening + hit[2].unwrap(), opening + hit[3].unwrap());
            let mut t: Text = source[..a].to_vec();
            t.extend(cs(typ));
            t.extend_from_slice(&source[b..]);
            result.push(t);
        }
        if result.len() >= 6 {
            break;
        }
    }
    result.truncate(6);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_width_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |t| s(t))),
        _ => None,
    }
}
