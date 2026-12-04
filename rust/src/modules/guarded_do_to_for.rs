//! guarded_do_to_for.py: a guarded `do { } while` counted loop written as the `for` it came from.
//! Complete for every argument (no keep-Python domain).
use super::csource::sub_with;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, find_text, finditer, group, re, re_m, rstrip, slice, slice_from, span, Edit};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "guarded_do_to_for";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn rs(p: &str) -> Regex {
    rx(&[&cs(p)], DOTALL)
}

fn strip(t: &[char]) -> &[char] {
    let mut a = 0;
    let mut b = t.len();
    while a < b && py_isspace(t[a]) {
        a += 1;
    }
    while b > a && py_isspace(t[b - 1]) {
        b -= 1;
    }
    &t[a..b]
}

fn ws_norm(t: &[char]) -> Text {
    let mut out = vec![];
    let mut in_ws = false;
    for &c in t {
        if py_isspace(c) {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

fn no_space(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

/// `_plain(text)`.
fn plain(text: &[char]) -> Text {
    let mut t = no_space(text);
    while t.first() == Some(&'(') && close_paren(&t, 0) == Some(t.len()) {
        t = t[1..t.len() - 1].to_vec();
    }
    t
}

/// `_loose(text)`.
fn loose(text: &[char]) -> Text {
    let cast = re(r"\(\s*(?:s32|int|signed(?:\s+int)?)\s*\)");
    plain(&sub_with(&cast, text, |_, _| vec![]))
}

/// `_call_end(text, opening)`: the index of the `)` closing the `(` at `opening`, -1 when it never closes.
fn call_end(text: &[char], opening: usize) -> isize {
    let mut depth = 0i64;
    for i in opening..text.len() {
        match text[i] {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return i as isize;
        }
    }
    -1
}

/// `_expanded(bound, helpers)`.
fn expanded(bound: &[char], helpers: &[(Text, (Text, Text))]) -> Option<Text> {
    let mut changed = false;
    let mut text = bound.to_vec();
    for (name, (ret, ptype)) in helpers {
        let pat = re(&format!(r"\b{}\s*\(", esc(name)));
        loop {
            let Some(hit) = pat.search(&text, 0) else { break };
            let end = call_end(&text, hit[1].unwrap() - 1);
            if end < 0 {
                return None;
            }
            let mut next = text[..hit[0].unwrap()].to_vec();
            next.extend(cs("(("));
            next.extend(ret);
            next.extend(cs(") ("));
            next.extend(ptype);
            next.extend(cs(") ("));
            next.extend(strip(&text[hit[1].unwrap()..end as usize]));
            next.extend(cs("))"));
            next.extend(&text[end as usize + 1..]);
            text = next;
            changed = true;
        }
    }
    let shift = re(r"\)\s*>>\s*([1-9])\b");
    let shifted = sub_with(&shift, &text, |t, m| {
        let n = group(t, m, 1)[0].to_digit(10).unwrap();
        cs(&format!(") / {}", 1u32 << n))
    });
    if shifted != text && re(r"\(\s*(?:u32|unsigned(?:\s+int)?)\s*\)").search(&text, 0).is_some() {
        text = shifted;
        changed = true;
    }
    changed.then_some(text)
}

/// `_guarded_bound(cond)`.
fn guarded_bound(cond: &[char]) -> Option<Text> {
    let cond = strip(cond);
    for p in [r"(.+?)\s*>\s*0\Z", r"0\s*<\s*(.+)\Z"] {
        if let Some(m) = rs(p).match_at(cond, 0) {
            return Some(group(cond, &m, 1).to_vec());
        }
    }
    None
}

/// A `_SHAPE`/`_BARE` match: spans of its groups pre, c, body and bound.
struct Shape {
    pre: (usize, usize),
    c: (usize, usize),
    body: (usize, usize),
    bound: (usize, usize),
}

fn variants_impl(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out: Vec<(String, Text)> = vec![];
    let ident = IDENT;
    let shape_re = rs(&format!(
        r"\A((?:\s*[A-Za-z_][\w \t*]*;)*)\s*({ident})\s*=\s*0\s*;\s*do\s*\{{(.*)\}}\s*while\s*\(\s*\2\s*<\s*([^;]+?)\s*\)\s*;\s*\Z"
    ));
    let bare_re = rs(&format!(
        r"\A((?:\s*[A-Za-z_][\w \t*]*;)*)\s*do\s*\{{(.*)\}}\s*while\s*\(\s*({ident})\s*<\s*([^;]+?)\s*\)\s*;\s*\Z"
    ));
    let helper_re = rs(&format!(
        r"\binline\s+static\s+([\w \t]+?)\s+({ident})\s*\(\s*([\w \t]+?)\s+({ident})\s*\)\s*\{{\s*return\s*\(\s*\1\s*\)\s*\4\s*;\s*\}}"
    ));
    let mut helpers: Vec<(Text, (Text, Text))> = vec![];
    for m in helper_re.find_all(clean) {
        let (n, v) = (group(clean, &m, 2).to_vec(), (ws_norm(group(clean, &m, 1)), ws_norm(group(clean, &m, 3))));
        match helpers.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = v,
            None => helpers.push((n, v)),
        }
    }
    let if_re = re(r"\bif\s*\(");
    let mut sites: Vec<(usize, usize, Vec<Text>)> = vec![];
    for hit in finditer(&if_re, clean, part.opening + 1, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let Some(shut) = close_paren(clean, he - 1) else { continue };
        if shut == 0 {
            continue;
        }
        let cond_span = (he, shut - 1);
        let Some(bound) = guarded_bound(slice(clean, cond_span.0, cond_span.1)) else { continue };
        let Some(block) = re(r"\s*\{").match_at(clean, shut) else { continue };
        let open_at = block[1].unwrap() - 1;
        let Some(end) = close(clean, open_at, '{', '}') else { continue };
        if re(r"\s*else\b").match_at(clean, end).is_some() {
            continue;
        }
        let inside = slice(clean, open_at + 1, end - 1);
        let mut start = hs;
        let shape: Shape;
        if let Some(m) = shape_re.match_at(inside, 0) {
            shape = Shape { pre: span(&m, 1), c: span(&m, 2), body: span(&m, 3), bound: span(&m, 4) };
        } else if let Some(m) = bare_re.match_at(inside, 0) {
            let c = group(inside, &m, 3);
            let before = re_m(&format!(r"^[ \t]*{}[ \t]*=[ \t]*0[ \t]*;[ \t]*\n[ \t]*\Z", esc(c)))
                .search(slice(clean, part.opening + 1, hs), 0);
            let Some(before) = before else { continue };
            if re(&format!(r"\b{}\b", esc(c))).search(&bound, 0).is_some() {
                continue;
            }
            start = part.opening + 1 + before[0].unwrap();
            shape = Shape { pre: span(&m, 1), c: span(&m, 3), body: span(&m, 2), bound: span(&m, 4) };
        } else {
            continue;
        }
        let shape_bound = slice(inside, shape.bound.0, shape.bound.1);
        if plain(shape_bound) != plain(&bound) && loose(shape_bound) != loose(&bound) {
            continue;
        }
        let counter = slice(inside, shape.c.0, shape.c.1);
        let body_at = open_at + 1 + shape.body.0;
        let body = slice(clean, body_at, open_at + 1 + shape.body.1);
        let tail_re = re(&format!(r"(?:{ident}\s*\+=\s*1|{ident}\s*\+\+|\+\+\s*{ident})\s*;\s*\Z"));
        let Some(tail) = tail_re.search(body, 0) else { continue };
        let tail_text = slice(body, tail[0].unwrap(), tail[1].unwrap());
        if find_text(tail_text, counter, 0).is_none() || re(r"\bcontinue\b").search(body, 0).is_some() {
            continue;
        }
        let main = rstrip(slice(source, body_at, body_at + tail[0].unwrap())).to_vec();
        let line = source[..hs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = source[line..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let pre_raw = slice(source, open_at + 1, open_at + 1 + shape.pre.1);
        let (mut a, mut b) = (0, pre_raw.len());
        while a < b && pre_raw[a] == '\n' {
            a += 1;
        }
        while b > a && pre_raw[b - 1] == '\n' {
            b -= 1;
        }
        let pre = &pre_raw[a..b];
        let loop_bound = slice(source, open_at + 1 + shape.bound.0, open_at + 1 + shape.bound.1).to_vec();
        let bound_text: Text = if plain(shape_bound) == plain(&bound) {
            let idx = find_text(slice(clean, he, shut - 1), &bound, 0).unwrap();
            slice(slice_from(source, he + idx), 0, bound.len()).to_vec()
        } else {
            loop_bound.clone()
        };
        let mut bounds = vec![bound_text];
        if let Some(e) = expanded(&loop_bound, &helpers) {
            bounds.push(e);
        }
        let mut texts: Vec<Text> = vec![];
        for t in bounds {
            let ind = st(&indent);
            let (c, tt, mm) = (st(counter), st(&t), st(&main));
            let lp = format!("{ind}  for ({c} = 0; {c} < {tt}; {c}++)\n{ind}  {{{mm}\n{ind}  }}");
            let pre_s = st(pre);
            let mut body_text = if !strip(pre).is_empty() {
                format!("{{\n{pre_s}\n{lp}\n{ind}}}")
            } else {
                format!("{{\n{lp}\n{ind}}}")
            };
            if start != hs {
                body_text = format!("{ind}{body_text}");
            }
            let bt = cs(&body_text);
            out.push((FAMILY.into(), edit(source, &[(start, end, bt.clone())])));
            texts.push(bt);
        }
        sites.push((start, end, texts));
    }
    let kept: Vec<&(usize, usize, Vec<Text>)> = sites
        .iter()
        .enumerate()
        .filter(|(i, site)| sites[..*i].iter().all(|o| site.0 >= o.1 || site.1 <= o.0))
        .map(|(_, s)| s)
        .collect();
    if kept.len() > 1 {
        let e: Vec<Edit> = kept.iter().map(|s| (s.0, s.1, s.2[0].clone())).collect();
        out.push((FAMILY.into(), edit(source, &e)));
        if kept.iter().any(|s| s.2.len() > 1) {
            let e: Vec<Edit> = kept.iter().map(|s| (s.0, s.1, s.2[s.2.len() - 1].clone())).collect();
            out.push((FAMILY.into(), edit(source, &e)));
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    variants_impl(source, name)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_do_to_for.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
