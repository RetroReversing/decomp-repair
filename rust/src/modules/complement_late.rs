//! complement_late.py: a mask's complement computed just before its use, and volatile member reads written plain.
//! Complete for every argument the Python accepts.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::{cs, escape};
use std::collections::BTreeMap;

const FAMILY: &str = "complement_late";
const PLAIN_FAMILY: &str = "volatile_member_read_plain";
const BOTH_FAMILY: &str = "complement_late_plain_reads";
const LIMIT: usize = 12;
type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_mentions(text, name)`: starts of `(?<![\w.>])name\b` in `text`.
fn mentions(text: &[char], name: &[char]) -> Vec<usize> {
    let r = re(&format!(r"(?<![\w.>]){}\b", esc(name)));
    finditer(&r, text, 0, text.len()).iter().map(|m| m[0].unwrap()).collect()
}

/// `_block_end(clean, at)`: the `}` closing the block around `at`, else the text's length.
fn block_end(clean: &[char], at: usize) -> usize {
    let mut depth = 0;
    for index in at..clean.len() {
        if clean[index] == '{' {
            depth += 1;
        } else if clean[index] == '}' {
            if depth == 0 {
                return index;
            }
            depth -= 1;
        }
    }
    clean.len()
}

fn find_from(t: &[char], c: char, from: usize) -> Option<usize> {
    (from..t.len()).find(|&i| t[i] == c)
}

/// `complement_late(source, name)`: `(source, start, block_end)` for each complement moved, both operand orders.
pub fn complement_late(source: &[char], name: &[char]) -> Vec<(Text, usize, usize)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let complement = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?:do\s*\{{\s*(?P<a>{IDENT})\s*=\s*~\s*(?P<m1>{IDENT})\s*;\s*\}}\s*while\s*\(\s*0\s*\)\s*;|(?P<b>{IDENT})\s*=\s*~\s*(?P<m2>{IDENT})\s*;)[ \t]*\n"
    ));
    let g = |k: &str| complement.names[k];
    let use_rx = re(&format!(r"(?P<indent>[ \t]*)(?P<y>{IDENT})\s*=\s*(?P<l>{IDENT})\s*(?P<op>[&|^])\s*(?P<r>{IDENT})\s*;[ \t]*$"));
    let u = |k: &str| use_rx.names[k];
    let mut out = vec![];
    for hit in finditer(&complement, clean, part.opening, part.end) {
        let (hs, he) = span(&hit, 0);
        let pick = |a: &str, b: &str| if hit[2 * g(a)].is_some() { group(clean, &hit, g(a)) } else { group(clean, &hit, g(b)) };
        let x = pick("a", "b").to_vec();
        let mask = pick("m1", "m2").to_vec();
        let end = block_end(clean, he);
        let later = mentions(slice(clean, he, part.end), &x);
        if later.len() != 1 || he + later[0] > end {
            continue;
        }
        let at = he + later[0];
        let line_start = (0..at).rev().find(|&i| clean[i] == '\n').map_or(0, |i| i + 1);
        let line_end = find_from(clean, '\n', line_start).unwrap_or(clean.len() - 1);
        let Some(m) = use_rx.match_at(slice(clean, line_start, line_end), 0) else { continue };
        let line = slice(clean, line_start, line_end);
        let (l, r) = (group(line, &m, u("l")), group(line, &m, u("r")));
        if (x != l && x != r) || l == r {
            continue;
        }
        let other = if l == &x[..] { r.to_vec() } else { l.to_vec() };
        let between = slice(clean, he, line_start);
        let me = esc(&mask);
        let bad = re(&format!(
            r"(?<![\w.>]){me}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+\s*{me}\b|\b{me}\s*\+\+"
        ));
        if bad.search(between, 0).is_some() || between.contains(&'{') || between.contains(&'}') {
            continue;
        }
        if re(&format!(r"(?<![\w.>]){}\s*=(?!=)", esc(&other))).search(between, 0).is_none() {
            continue;
        }
        let indent = group(line, &m, u("indent")).to_vec();
        let (y, op) = (group(line, &m, u("y")).to_vec(), group(line, &m, u("op")).to_vec());
        let mut comp = indent.clone();
        comp.extend_from_slice(&x);
        comp.extend(cs(" = ~"));
        comp.extend_from_slice(&mask);
        comp.extend(cs(";\n"));
        for (left, right) in [(&other, &x), (&x, &other)] {
            let mut text = slice(source, 0, hs).to_vec();
            text.extend_from_slice(slice(source, he, line_start));
            text.extend_from_slice(&comp);
            text.extend_from_slice(&indent);
            text.extend_from_slice(&y);
            text.extend(cs(" = "));
            text.extend_from_slice(left);
            text.push(' ');
            text.extend_from_slice(&op);
            text.push(' ');
            text.extend_from_slice(right);
            text.push(';');
            text.extend_from_slice(slice(source, line_end, source.len()));
            out.push((text, hs, end - (he - hs) + comp.len()));
        }
    }
    out
}

/// `plain_reads(source, name, start=None, end=None)`.
pub fn plain_reads(source: &[char], name: &[char], start: Option<usize>, end: Option<usize>) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let member = re(&format!(
        r"\bvolatile\s+(?P<type>(?:unsigned\s+|signed\s+)?{IDENT})\s+(?P<field>{IDENT})\s*;"
    ));
    let (mt, mf) = (member.names["type"], member.names["field"]);
    let head = slice(source, 0, part.opening);
    let ws = re(r"\s+");
    let mut fields: BTreeMap<Text, Text> = BTreeMap::new();
    for m in finditer(&member, head, 0, head.len()) {
        let ty = group(head, &m, mt);
        let mut norm = vec![];
        let mut at = 0;
        for w in finditer(&ws, ty, 0, ty.len()) {
            norm.extend_from_slice(&ty[at..w[0].unwrap()]);
            norm.push(' ');
            at = w[1].unwrap();
        }
        norm.extend_from_slice(&ty[at..]);
        fields.insert(group(head, &m, mf).to_vec(), norm);
    }
    if fields.is_empty() {
        return vec![];
    }
    let (lo, hi) = (start.unwrap_or(part.opening), end.unwrap_or(part.end));
    let pattern = re_m(&format!(
        r"^([ \t]*{IDENT}\s*=\s*)(?P<lv>{IDENT}(?:\s*\[[^\]\n]*\])?\s*(?:\.|->)\s*(?P<f>{IDENT}))\s*;"
    ));
    let (lv, f) = (pattern.names["lv"], pattern.names["f"]);
    let mut reads: Vec<Edit> = vec![];
    for hit in finditer(&pattern, &part.clean, lo, hi) {
        if let Some(ty) = fields.get(group(&part.clean, &hit, f)) {
            let (a, b) = span(&hit, lv);
            let mut rep = cs("*(");
            rep.extend_from_slice(ty);
            rep.extend(cs(" *)&"));
            rep.extend_from_slice(slice(source, a, b));
            reads.push((a, b, rep));
        }
    }
    let mut out = vec![];
    if reads.len() > 1 {
        out.push(edit(source, &reads));
    }
    for r in &reads {
        out.push(edit(source, std::slice::from_ref(r)));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut out: Vec<(String, Text)> = vec![];
    for (text, start, end) in complement_late(source, name) {
        out.push((FAMILY.to_string(), text.clone()));
        for plain in plain_reads(&text, name, Some(start), Some(end)).into_iter().take(1) {
            out.push((BOTH_FAMILY.to_string(), plain));
        }
    }
    out.extend(plain_reads(source, name, None, None).into_iter().take(4).map(|t| (PLAIN_FAMILY.to_string(), t)));
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "complement_late.complement_late" => {
            Some(list(&complement_late(&text(a[0]), &text(a[1])), |(t, st, e)| tuple(&[s(t), st.to_string(), e.to_string()])))
        }
        "complement_late.plain_reads" => {
            let opt_i = |k: usize| -> Option<Option<usize>> {
                match a.get(k) {
                    None | Some(&"none") => Some(None),
                    Some(v) if v.starts_with('-') => None,
                    Some(v) => Some(Some(int(v) as usize)),
                }
            };
            let (Some(st), Some(e)) = (opt_i(2), opt_i(3)) else { return Some("ni".into()) };
            Some(list(&plain_reads(&text(a[0]), &text(a[1]), st, e), |t| s(t)))
        }
        "complement_late.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
