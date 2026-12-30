//! shared_product_repairs.py: products a function uses twice each, computed into locals of their own together.
use super::csource::{blank, find};
use super::pattern_repairs::close;
use super::loop_address_hoist_repairs::{loops_of, starts_statement, straight_path};
use super::wave3_m_util::{find_ch, grp, rfind_ch, strip};
use super::{cs, escape, rx};
use crate::scan::py_isspace;

const FAMILY: &str = "shared_product_local";
const IDENT: &str = r"[A-Za-z_]\w*";
const TYPES: &str = r"(?:float|f32|double|f64|int|s32|u32|unsigned\s+int)";
const REACH: usize = 4;
type Text = Vec<char>;

/// Python `t[a:b]` for possibly negative bounds.
fn pyslice(t: &[char], a: isize, b: isize) -> &[char] {
    let n = t.len() as isize;
    let f = |x: isize| if x < 0 { (x + n).max(0) } else { x.min(n) } as usize;
    let (a, b) = (f(a), f(b));
    if a >= b { &t[0..0] } else { &t[a..b] }
}

fn split_char(t: &[char], sep: char) -> Vec<&[char]> {
    let mut out = vec![];
    let mut last = 0;
    for (i, &c) in t.iter().enumerate() { if c == sep { out.push(&t[last..i]); last = i + 1; } }
    out.push(&t[last..]);
    out
}

/// `_declared_type(signature, body, name)`.
pub fn declared_type(signature: &[char], body: &[char], name: &[char]) -> Option<Text> {
    let open = signature.iter().position(|&c| c == '(').map_or(-1, |x| x as isize);
    let shut = signature.iter().rposition(|&c| c == ')').map_or(-1, |x| x as isize);
    let inside = pyslice(signature, open + 1, shut);
    let mut pieces = split_char(inside, ',');
    pieces.extend(split_char(body, ';'));
    let head = rx(&[&cs(&format!(r"\s*(?:static\s+|register\s+)?({TYPES})\s+(.*)$"))], crate::pyre::DOTALL);
    let findall = rx(&[&cs(&format!(r"(?:^|,)\s*\**\s*({IDENT})"))], 0);
    for piece in pieces {
        let mut p = strip(piece);
        while p.first() == Some(&'{') { p = &p[1..]; }
        let p = strip(p);
        let Some(m) = head.match_at(p, 0) else { continue };
        let rest = grp(p, &m, 2).unwrap();
        if findall.find_all(rest).iter().any(|n| grp(rest, n, 1).unwrap() == name) {
            let ty = grp(p, &m, 1).unwrap();
            let mut out: Text = vec![];
            let mut word = false;
            for &c in ty {
                if py_isspace(c) { word = false; } else { if !word && !out.is_empty() { out.push(' '); } word = true; out.push(c); }
            }
            return Some(out);
        }
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{');
    let Some(opening) = opening else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 { return vec![]; }
    let body = &clean[opening..end];
    let signature = &clean[span.0.min(opening)..opening];
    let product = rx(&[&cs(&format!(r"\(\s*({IDENT})\s*\*\s*({IDENT})\s*\)"))], 0);
    let mut counts: Vec<((Text, Text), Vec<(usize, usize)>)> = vec![];
    for m in product.find_all(body) {
        let key = (grp(body, &m, 1).unwrap().to_vec(), grp(body, &m, 2).unwrap().to_vec());
        let sp = (m[0].unwrap(), m[1].unwrap());
        match counts.iter_mut().find(|(k, _)| *k == key) { Some(e) => e.1.push(sp), None => counts.push((key, vec![sp])) }
    }
    let products: Vec<_> = counts.into_iter().filter(|((a, b), h)| h.len() >= 2 && a != b).collect();
    if products.is_empty() { return vec![]; }
    let mut kinds: Vec<Text> = vec![];
    for ((a, b), _) in &products {
        let ta = declared_type(signature, body, a);
        let tb = declared_type(signature, body, b);
        match (ta, tb) {
            (Some(x), Some(y)) if x == y => { if !kinds.contains(&x) { kinds.push(x); } }
            _ => return vec![],
        }
    }
    if kinds.len() != 1 { return vec![]; }
    let kind = kinds.pop().unwrap();
    let used: Vec<Text> = rx(&[&cs(IDENT)], 0).find_all(body).iter().map(|m| grp(body, m, 0).unwrap().to_vec()).collect();
    let mut names: Vec<Text> = vec![];
    for ((a, b), _) in &products {
        let mut local = cs("__repair_");
        local.extend_from_slice(a);
        local.push('_');
        local.extend_from_slice(b);
        if used.contains(&local) { return vec![]; }
        names.push(local);
    }
    let first = products.iter().flat_map(|(_, h)| h.iter().map(|x| x.0)).min().unwrap();
    let mut operands: Vec<Text> = vec![];
    for ((a, b), _) in &products { for x in [a, b] { if !operands.contains(x) { operands.push(x.clone()); } } }
    operands.sort();
    let alt: String = operands.iter().map(|o| escape(o).iter().collect::<String>()).collect::<Vec<_>>().join("|");
    let write = rx(&[&cs(&format!(
        r"(?<![\w.>])(?:{alt})\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?&)\s*(?:{alt})\b|(?:\+\+|--)\s*(?:{alt})\b"))], 0);
    let braces = rx(&[&cs(r"[{}]")], 0);
    let mut boundaries: Vec<usize> = vec![];
    let mut pos: isize = rfind_ch(body, ';', 0, first).map_or(-1, |x| x as isize);
    while pos > 0 && boundaries.len() < REACH {
        let p = pos as usize;
        boundaries.push(find_ch(body, '\n', p, body.len()).map_or(0, |x| x + 1));
        let previous: isize = rfind_ch(body, ';', 0, p).map_or(-1, |x| x as isize);
        let a = if previous >= 0 { previous as usize + 1 } else { 1 };
        let statement = pyslice(body, a as isize, p as isize + 1);
        if write.search(statement, 0).is_some() || braces.search(statement, 0).is_some() { break; }
        pos = previous;
    }
    if boundaries.is_empty() { return vec![]; }
    let line_start = rfind_ch(body, '\n', 0, first).map_or(0, |x| x + 1);
    let indent: Text = body[line_start..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
    let declaration_at = find_ch(body, '\n', 1, body.len()).map_or(0, |x| x + 1);
    let mut result: Vec<(Text, Text)> = vec![];
    let ends: Vec<usize> = products.iter().flat_map(|(_, h)| h.iter().map(|x| x.1)).collect();
    let last = ends.iter().copied().max().unwrap_or(first);
    // a loop round a use runs what follows the use before it runs the use again
    let reach = loops_of(body, 0, body.len()).iter().filter(|l| ends.iter().any(|&e| l.0 < e && e <= l.1)).map(|l| l.1).fold(last, usize::max);
    for at in boundaries {
        let held = starts_statement(body, at)
            && write.search(&body[at..reach.min(body.len()).max(at)], 0).is_none()
            && products.iter().all(|(_, h)| h.iter().all(|x| straight_path(body, at, x.0)));
        if !held {
            continue;
        }
        let text: Text = source[..end.min(source.len())].to_vec();
        let mut uses: Vec<((usize, usize), &Text)> = vec![];
        for ((_, hits), local) in products.iter().zip(names.iter()) { for h in hits { uses.push((*h, local)); } }
        uses.sort_by(|x, y| y.0 .0.cmp(&x.0 .0));
        let mut rel: Text = text[opening..].to_vec();
        for (h, local) in &uses {
            let mut t: Text = rel[..h.0].to_vec();
            t.extend_from_slice(local);
            t.extend_from_slice(&rel[h.1.min(rel.len())..]);
            rel = t;
        }
        let mut assignments: Text = vec![];
        for (((a, b), _), local) in products.iter().zip(names.iter()) {
            assignments.extend_from_slice(&indent);
            assignments.extend_from_slice(local);
            assignments.extend(cs(" = "));
            assignments.extend_from_slice(a);
            assignments.extend(cs(" * "));
            assignments.extend_from_slice(b);
            assignments.extend(cs(";\n"));
        }
        let shift: isize = uses.iter().filter(|(h, _)| h.0 < at).map(|(h, l)| l.len() as isize - (h.1 - h.0) as isize).sum();
        let cut = (at as isize + shift).max(0) as usize;
        let cut = cut.min(rel.len());
        let mut t: Text = rel[..cut].to_vec();
        t.extend(assignments);
        t.extend_from_slice(&rel[cut..]);
        rel = t;
        let mut decls: Text = vec![];
        for local in &names {
            decls.extend_from_slice(&indent);
            decls.extend_from_slice(&kind);
            decls.push(' ');
            decls.extend_from_slice(local);
            decls.extend(cs(";\n"));
        }
        let d = declaration_at.min(rel.len());
        let mut t: Text = rel[..d].to_vec();
        t.extend(decls);
        t.extend_from_slice(&rel[d..]);
        let mut candidate: Text = text[..opening].to_vec();
        candidate.extend(t);
        candidate.extend_from_slice(&source[end.min(source.len())..]);
        if candidate != source && !result.iter().any(|(_, c)| *c == candidate) { result.push((cs(FAMILY), candidate)); }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_product_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod audit14_tests {
    use super::*;

    #[test]
    fn a_factor_set_between_the_uses_keeps_the_products_apart() {
        let src = "void f(f32 a, f32 b) {\n    f32 x;\n    f32 y;\n    x = (a * b) + 1.0f;\n    y = (a * b) + x;\n    g(y);\n}\n";
        assert!(!variants(&cs(src), &cs("f")).is_empty());
        assert!(variants(&cs(&src.replace("    y = (a", "    a = h();\n    y = (a")), &cs("f")).is_empty());
    }
}
