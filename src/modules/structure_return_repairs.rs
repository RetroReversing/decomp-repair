//! structure_return_repairs.py: a `void f(Rec *out, ...)` ending in `*out = value;` written as `Rec f(...)` returning `value`.
use super::csource::{blank, find, strip};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, group, re, re_m, slice, span, IDENT};
use super::escape;

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name, header='')`: one `structure_return` child, or none.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(mut part) = view(source, name) else { return vec![] };
    if let Some(e) = close(&part.clean, part.opening, '{', '}') {
        if e != 0 {
            part.end = e;
        }
    }
    let body = part.body().to_vec();
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&body, 0).is_some() {
        return vec![];
    }
    let Some((start, _)) = find(source, name) else { return vec![] };
    let n = esc(name);
    let head = slice(&part.clean, start, part.opening);
    let Some(sig) = re(&format!(r"\s*void\s+{n}\s*\(\s*({IDENT})\s*\*\s*({IDENT})\s*,([^()]*)\)\s*\Z")).match_at(head, 0) else {
        return vec![];
    };
    let (record, output, args) = (group(head, &sig, 1), group(head, &sig, 2), group(head, &sig, 3));
    let context = blank(&cat(&[header, &['\n'], slice(source, 0, start)]));
    let (r, o) = (esc(record), esc(output));
    if re(&format!(r"\btypedef\s+struct\s*(?:{IDENT}\s*)?{{[^{{}}]+}}\s*{r}\s*;")).search(&context, 0).is_none() {
        return vec![];
    }
    let call = re(&format!(r"\b{n}\s*\("));
    if call.search(&context, 0).is_some() || call.search(&body, 0).is_some() {
        return vec![];
    }
    let all = cat(&[header, &['\n'], source]);
    if re_m(&format!(r"^\s*#\s*define\s+(?:{r}|{o})\b")).search(&all, 0).is_some() {
        return vec![];
    }
    let Some(tail) = re(&format!(r"\*\s*{o}\s*=\s*({IDENT})\s*;\s*$")).search(&body, 0) else { return vec![] };
    if re(&format!(r"\b{o}\b")).find_all(&body).len() != 1 {
        return vec![];
    }
    let value = group(&body, &tail, 1).to_vec();
    if re(&format!(r"\b{r}\s+{}\s*;", esc(&value))).search(&body, 0).is_none() {
        return vec![];
    }
    let (t0, t1) = span(&tail, 0);
    if re(r"\breturn\b").search(slice(&body, 0, t0), 0).is_some() {
        return vec![];
    }
    let sig_text = cat(&[record, &[' '], name, &['('], strip(args), &[')', '\n']]);
    let ret = cat(&[&"return ".chars().collect::<Vec<_>>(), &value, &[';', '\n']]);
    let edits = vec![(start, part.opening, sig_text), (part.opening + 1 + t0, part.opening + 1 + t1, ret)];
    vec![("structure_return".to_string(), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "structure_return_repairs.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
