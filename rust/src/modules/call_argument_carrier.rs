//! call_argument_carrier.py: a masked call result, `v = (f(A) + K) & M;`, through one carrier local.
use super::csource::{find_char, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice, span, Edit};
use super::{cs, escape};

const FAMILY: &str = "call_argument_carrier";
const LIMIT: usize = 8;
const TERM: &str = r"(?:[^;()]|\([^;()]*\))+?";

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn s(t: &str) -> Text {
    t.chars().collect()
}

fn top_level_comma(text: &[char]) -> bool {
    let mut depth = 0i64;
    for &ch in text {
        depth += (ch == '(' || ch == '[') as i64;
        depth -= (ch == ')' || ch == ']') as i64;
        if ch == ',' && depth == 0 {
            return true;
        }
    }
    false
}

fn carrier(body: &[char]) -> Text {
    let (mut name, mut n) = (s("carry"), 1);
    while re(&format!(r"\b{}\b", esc(&name))).search(body, 0).is_some() {
        n += 1;
        name = s(&format!("carry{n}"));
    }
    name
}

/// `variants(source, name)`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let head = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*\(\s*({IDENT})\s*\("));
    let rest_re = re(&format!(r"\s*([-+|^])\s*({TERM})\s*\)\s*&\s*({TERM})\s*;"));
    let call_bad = re(&format!(r"\b{IDENT}\s*\(|(?<![=!<>])=(?!=)|\+\+|--"));
    let mut sites: Vec<(Vec<Option<usize>>, Vec<Option<usize>>, Text)> = vec![];
    for hit in finditer(&head, clean, part.opening, part.end) {
        let f: String = group(clean, &hit, 3).iter().collect();
        if ["if", "while", "for", "switch", "return", "sizeof"].contains(&f.as_str()) {
            continue;
        }
        let call_open = hit[1].unwrap() - 1;
        let Some(call_close) = close_paren(clean, call_open) else { continue };
        if call_close > part.end {
            continue;
        }
        let rest = rest_re.match_at(clean, call_close);
        let arg: Text = strip(&source[call_open + 1..call_close - 1]).to_vec();
        let Some(rest) = rest else { continue };
        if arg.is_empty()
            || top_level_comma(&arg)
            || call_bad.search(&arg, 0).is_some()
            || re(&format!(r"\b{}\b", esc(group(clean, &hit, 2)))).search(&arg, 0).is_some()
        {
            continue;
        }
        sites.push((hit, rest, arg));
    }
    if sites.is_empty() {
        return vec![];
    }
    let c = carrier(slice(clean, part.opening, part.end));
    let newline = find_char(clean, '\n', part.opening);
    if newline < 0 || newline as usize > part.end {
        return vec![];
    }
    let newline = newline as usize;
    let ind0 = group(clean, &sites[0].0, 1);
    let ind: Text = if ind0.is_empty() { s("    ") } else { ind0.to_vec() };
    let mut decl: Text = ind.clone();
    decl.extend(s("s32 "));
    decl.extend_from_slice(&c);
    decl.extend(s(";\n"));
    let declaration: Edit = (newline + 1, newline + 1, decl);
    let form = |site: &(Vec<Option<usize>>, Vec<Option<usize>>, Text), which: usize| -> Edit {
        let (hit, rest, arg) = site;
        let (i, v, f) = (group(clean, hit, 1), group(clean, hit, 2), group(clean, hit, 3));
        let op = group(clean, rest, 1);
        let k = strip(group(clean, rest, 2));
        let m = strip(group(clean, rest, 3));
        let mut t: Text = vec![];
        let mut put = |x: &[char]| t.extend_from_slice(x);
        put(&c);
        put(&s(" = "));
        put(arg);
        put(&s(";\n"));
        put(i);
        put(&c);
        if which == 0 {
            put(&s(" = "));
            put(f);
            put(&s("("));
            put(&c);
            put(&s(") "));
            put(op);
            put(&s(" "));
            put(k);
            put(&s(";\n"));
            put(i);
            put(v);
            put(&s(" = "));
            put(&c);
            put(&s(" & "));
            put(m);
            put(&s(";"));
        } else {
            put(&s(" = "));
            put(f);
            put(&s("("));
            put(&c);
            put(&s(");\n"));
            put(i);
            put(v);
            put(&s(" = ("));
            put(&c);
            put(&s(" "));
            put(op);
            put(&s(" "));
            put(k);
            put(&s(") & "));
            put(m);
            put(&s(";"));
        }
        (span(hit, 2).0, rest[1].unwrap(), t)
    };
    let mut out: Vec<(String, Text)> = vec![];
    if sites.len() > 1 {
        let mut edits = vec![declaration.clone()];
        edits.extend(sites.iter().map(|x| form(x, 0)));
        out.push((FAMILY.into(), edit(source, &edits)));
    }
    for site in &sites {
        for which in 0..2 {
            out.push((FAMILY.into(), edit(source, &[declaration.clone(), form(site, which)])));
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_argument_carrier.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s_(&cs(f)), s_(t)])))
        }
        n if n.starts_with("call_argument_carrier.") => Some("ni".into()),
        _ => None,
    }
}

fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}
