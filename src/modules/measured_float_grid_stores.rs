//! measured_float_grid_stores.py: a staged 3-by-3 float grid whose stores the target schedules differently.
//! `variants(source, name, rows)`: `rows` is a list of `(marker, target, candidate)` strings. `None` (`ni`) only where
//! Python would raise (`_products` of a `view` that is gone).
use super::csource::{find, strip, sub, sub_with};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::wave3_m_util::fullmatch;
use super::cs;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "measured_float_grid_stores";
const FLOAT: &str = r"(?:f32|float)";
const FLOAT_LITERAL: &str = r"(?:[0-9]+\.[0-9]*|\.[0-9]+)[fF]";

fn term() -> String { format!(r"(?:{FLOAT_LITERAL}|{IDENT})") }
fn pure() -> String { let t = term(); format!(r"{t}(?:\s*[+*\-]\s*{t})?") }

fn full(p: &str, t: &[char]) -> Option<Caps> { fullmatch(&[&cs(p)], 0, t) }

fn store_re() -> crate::pyre::Regex {
    re_m(&format!(r"^([ \t]*)({IDENT})\s*\[\s*([0-2])\s*\]\s*\[\s*([0-2])\s*\]\s*=\s*([^;{{}}\n]+)\s*;[ \t]*$"))
}
fn decl_re() -> crate::pyre::Regex {
    re_m(&format!(r"^[ \t]*(?:register[ \t]+)?{FLOAT}[ \t]+({IDENT})\s*=\s*([^;\n]+);[ \t]*\n"))
}
fn padding_re() -> crate::pyre::Regex { re_m(&format!(r"^[ \t]*volatile (?:f64|double) ({IDENT})\[1\];[ \t]*\n")) }

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| group(t, m, 0).to_vec()).collect()
}

fn split_comma(t: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let mut cur = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i] == ',' && t.get(i + 1) == Some(&' ') { out.push(std::mem::take(&mut cur)); i += 2; } else { cur.push(t[i]); i += 1; }
    }
    out.push(cur);
    out
}

fn mismatched_float_stores(rows: &[(Text, Text, Text)]) -> bool {
    let fp = r"swc1 \$f\d+, (?:0x[0-9a-f]+|\d+)?\((\$\w+)\)";
    for (marker, target, candidate) in rows {
        if *marker == [' '] { continue }
        if let (Some(a), Some(b)) = (full(fp, target), full(fp, candidate)) {
            if group(target, &a, 1) == group(candidate, &b, 1) && split_comma(target)[1] != split_comma(candidate)[1] { return true }
        }
    }
    false
}

fn word_count(name: &[char], t: &[char]) -> usize {
    let w = re(&format!(r"\b{}\b", name.iter().collect::<String>()));
    finditer(&w, t, 0, t.len()).len()
}

fn grid(part: &View, name: &[char]) -> Vec<Caps> {
    let clean = &part.clean;
    let stores = finditer(&store_re(), clean, part.opening + 1, part.end);
    if stores.len() != 9 { return vec![] }
    let mut cells: Vec<(Text, Text)> = vec![];
    for m in &stores {
        let c = (group(clean, m, 3).to_vec(), group(clean, m, 4).to_vec());
        if !cells.contains(&c) { cells.push(c); }
    }
    let base = group(clean, &stores[0], 2).to_vec();
    if cells.len() != 9 || stores.iter().any(|m| group(clean, m, 2) != &base[..]) { return vec![] }
    let (start, _) = find(&part.source, name).unwrap();
    let signature = slice(clean, start, part.opening);
    let b: String = base.iter().collect();
    if !re(&format!(r"(?:[(,]\s*){FLOAT}\s+{b}\s*\[\s*3\s*\]\s*\[\s*3\s*\]\s*\)")).search(signature, 0).is_some() { return vec![] }
    for w in stores.windows(2) {
        if !strip(slice(clean, span(&w[0], 0).1, span(&w[1], 0).0)).is_empty() { return vec![] }
    }
    if full(r"\s*}\s*", slice(clean, span(&stores[8], 0).1, part.end)).is_none() { return vec![] }
    stores
}

fn normalize(source: &[char], part: &View, stores: &[Caps]) -> Option<Text> {
    let clean = &part.clean;
    let pure = pure();
    if stores.iter().any(|m| full(&pure, group(clean, m, 5)).is_none()) { return None }
    let first = span(&stores[0], 0).0;
    let prefix = slice(clean, part.opening + 1, first);
    if !strip(&sub(&decl_re(), &sub(&padding_re(), prefix, &[]), &[])).is_empty() { return None }
    let declarations = finditer(&decl_re(), clean, part.opening + 1, first);
    let mut decls: Vec<(Text, Caps)> = vec![];
    for m in &declarations {
        let n = group(clean, m, 1).to_vec();
        if let Some(e) = decls.iter_mut().find(|e| e.0 == n) { e.1 = m.clone(); } else { decls.push((n, m.clone())); }
    }
    let rhs_ok = format!(r"(?:{pure}|{IDENT}\s*->\s*{IDENT})");
    if declarations.len() != decls.len() || declarations.iter().any(|m| full(&rhs_ok, group(clean, m, 2)).is_none()) { return None }
    let lit = re(FLOAT_LITERAL);
    let mut inline: Vec<(Text, Caps)> = vec![];
    for (name, declaration) in &decls {
        let rhs = group(clean, declaration, 2);
        if full(&pure, rhs).is_none() || idents(rhs).contains(name) { continue }
        let inputs = idents(&sub(&lit, rhs, &[]));
        if inputs.iter().any(|i| match decls.iter().find(|e| &e.0 == i) { None => true, Some(d) => span(&d.1, 0).1 > span(declaration, 0).0 }) { continue }
        if word_count(name, part.body()) != 2 { continue }
        let w = re(&format!(r"\b{}\b", name.iter().collect::<String>()));
        if stores.iter().any(|m| w.search(group(clean, m, 5), 0).is_some()) { inline.push((name.clone(), declaration.clone())); }
    }
    if inline.len() < 4 { return None }
    let mut sorted: Vec<&Caps> = stores.iter().collect();
    sorted.sort_by(|a, b| (group(clean, a, 3), group(clean, a, 4)).cmp(&(group(clean, b, 3), group(clean, b, 4))));
    let term_re = re(&term());
    let mut result: Vec<Text> = vec![];
    for m in sorted {
        let expr = group(clean, m, 5);
        let rhs = sub_with(&term_re, expr, |t, c| {
            let hit = group(t, c, 0);
            match inline.iter().find(|e| e.0 == hit) {
                Some((_, d)) => { let mut r = cs("("); r.extend_from_slice(group(clean, d, 2)); r.push(')'); r }
                None => hit.to_vec(),
            }
        });
        if idents(&sub(&lit, &rhs, &[])).iter().any(|t| !decls.iter().any(|e| &e.0 == t)) { return None }
        let mut line = group(clean, m, 1).to_vec();
        line.extend_from_slice(group(clean, m, 2));
        line.push('[');
        line.extend_from_slice(group(clean, m, 3));
        line.extend(cs("]["));
        line.extend_from_slice(group(clean, m, 4));
        line.extend(cs("] = "));
        line.extend_from_slice(&rhs);
        line.push(';');
        result.push(line);
    }
    let mut edits: Vec<Edit> = inline.iter().map(|(_, m)| { let (a, b) = span(m, 0); (a, b, vec![]) }).collect();
    for pad in finditer(&padding_re(), clean, part.opening + 1, first) {
        if word_count(group(clean, &pad, 1), part.body()) == 1 { let (a, b) = span(&pad, 0); edits.push((a, b, vec![])); }
    }
    let joined: Text = result.join(&'\n');
    edits.push((first, span(&stores[8], 0).1, joined));
    Some(edit(source, &edits))
}

fn products(source: &[char], part: &View) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let mut declarations: Vec<(Text, Caps)> = vec![];
    for m in finditer(&decl_re(), clean, part.opening + 1, part.end) {
        let n = group(clean, &m, 1).to_vec();
        if let Some(e) = declarations.iter_mut().find(|e| e.0 == n) { e.1 = m; } else { declarations.push((n, m)); }
    }
    let product = format!(r"({IDENT})\s*\*\s*({IDENT})");
    let mut result = vec![];
    for (_, decl) in &declarations {
        if let Some(p) = full(&product, group(clean, decl, 2)) {
            let rhs = group(clean, decl, 2);
            let (left, right) = (group(rhs, &p, 1), group(rhs, &p, 2));
            let (l, r) = (declarations.iter().find(|e| e.0 == left), declarations.iter().find(|e| e.0 == right));
            if let (true, Some(l), Some(r)) = (left != right, l, r) {
                if span(&l.1, 0).1.max(span(&r.1, 0).1) <= span(decl, 0).0 {
                    let mut rep = right.to_vec();
                    rep.extend(cs(" * "));
                    rep.extend_from_slice(left);
                    let (a, b) = span(decl, 2);
                    result.push((cs(FAMILY), edit(source, &[(a, b, rep)])));
                }
            }
        }
    }
    result.truncate(15);
    result
}

pub fn variants(source: &[char], name: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(Text, Text)>> {
    let register_products = rows.iter().any(|(m, t, c)| *m == ['r'] && t.starts_with(&cs("mul.s ")) && c.starts_with(&cs("mul.s ")));
    let store_offsets = mismatched_float_stores(rows);
    if !source.contains(&'[') || !(store_offsets || register_products) { return Some(vec![]) }
    let part = view(source, name);
    let stores = match &part { Some(p) => grid(p, name), None => vec![] };
    let Some(part) = part else { return Some(vec![]) };
    if stores.is_empty() { return Some(vec![]) }
    if store_offsets {
        if let Some(normal) = normalize(source, &part, &stores) {
            let mut out = vec![(cs(FAMILY), normal.clone())];
            let again = view(&normal, name)?;
            out.extend(products(&normal, &again));
            return Some(out);
        }
    }
    let clean = &part.clean;
    if register_products && stores.iter().any(|m| group(clean, m, 5).contains(&'('))
        && stores.iter().all(|m| full(r"[\w. +*()\-]+", group(clean, m, 5)).is_some()) {
        return Some(products(source, &part));
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_float_grid_stores.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[2]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
