//! operand_order_repairs.py: bounded operand-order hypotheses (`a == b` as `b == a`, unsigned products reordered).
use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

fn starts(t: &[char], prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| {
        let p = cs(p);
        t.len() >= p.len() && t[..p.len()] == p[..]
    })
}

fn idents(t: &[char]) -> BTreeSet<Text> {
    let rx = re(IDENT);
    finditer(&rx, t, 0, t.len()).iter().map(|m| group(t, m, 0).to_vec()).collect()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut scope = part.clean.clone();
    scope.push('\n');
    scope.extend_from_slice(header);
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&scope, 0).is_some() {
        return vec![];
    }
    let define = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"));
    let macros: BTreeSet<Text> = finditer(&define, &scope, 0, scope.len()).iter().map(|m| group(&scope, m, 1).to_vec()).collect();
    let body = part.body();
    let mut result: Vec<(Text, Text)> = vec![];
    let read = format!(r"{IDENT}(?:(?:->|\.){IDENT})*(?:\[\s*{IDENT}\s*\])?");
    let pattern = re(&format!(r"(?<![\w.>])(?P<a>{read})\s*(?P<op>==|!=)\s*(?P<b>{read})(?![\w.\[>])"));
    let (ga, gop, gb) = (pattern.names["a"], pattern.names["op"], pattern.names["b"]);
    for m in finditer(&pattern, body, 0, body.len()) {
        let (a, b) = (group(body, &m, ga), group(body, &m, gb));
        let (s0, e0) = span(&m, 0);
        let mut joined = a.to_vec();
        joined.push(' ');
        joined.extend_from_slice(b);
        if a == b || idents(&joined).iter().any(|i| macros.contains(i)) {
            continue;
        }
        let before = rstrip(slice(body, 0, s0));
        let after = lstrip(slice_from(body, e0));
        if (!before.is_empty() && "+-*/&|!<>=".contains(*before.last().unwrap()))
            || starts(after, &["(", "++", "--", "->", ".", "[", "+", "-", "*", "/", "&", "|", "<", ">", "="])
        {
            continue;
        }
        let start = part.opening + 1 + s0;
        let mut replacement = b.to_vec();
        replacement.push(' ');
        replacement.extend_from_slice(group(body, &m, gop));
        replacement.push(' ');
        replacement.extend_from_slice(a);
        result.push((cs("comparison_operand_order"), edit(source, &[(start, part.opening + 1 + e0, replacement)])));
        if result.len() == 4 {
            break;
        }
    }
    let lo = find(source, name).unwrap().0;
    let unsigned_rx = re(&format!(r"\b(?:u32|unsigned\s+int)\s+({IDENT})\b"));
    let region = slice(&part.clean, lo, part.end);
    let unsigned: BTreeSet<Text> = finditer(&unsigned_rx, region, 0, region.len()).iter().map(|m| group(region, m, 1).to_vec()).collect();
    let product = re(&format!(r"(?<![\w.>])({IDENT})\s*\*\s*({IDENT})\s*\*\s*({IDENT})(?!\w)"));
    for m in finditer(&product, body, 0, body.len()) {
        let (a, b, c) = (group(body, &m, 1), group(body, &m, 2), group(body, &m, 3));
        let trio: BTreeSet<Text> = [a.to_vec(), b.to_vec(), c.to_vec()].into_iter().collect();
        if !trio.is_subset(&unsigned) || trio.iter().any(|x| macros.contains(x)) {
            continue;
        }
        let (s0, e0) = span(&m, 0);
        let before = rstrip(slice(body, 0, s0));
        let after = lstrip(slice_from(body, e0));
        if (!before.is_empty() && "*/.>".contains(*before.last().unwrap())) || starts(after, &["(", "[", ".", "->", "*", "/", "++", "--"]) {
            continue;
        }
        let (start, end) = (part.opening + 1 + s0, part.opening + 1 + e0);
        let cat = |x: &[&[char]]| -> Text { x.concat() };
        let (mul, open, shut) = (cs(" * "), cs(" * ("), cs(")"));
        for replacement in [cat(&[c, &mul, b, &mul, a]), cat(&[a, &open, b, &mul, c, &shut])] {
            result.push((cs("integer_product_order"), edit(source, &[(start, end, replacement)])));
        }
        break;
    }
    result.truncate(6);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "operand_order_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
