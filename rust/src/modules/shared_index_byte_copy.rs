//! Rust twin of `shared_index_byte_copy.py`: a masked index shared by the two arms of an `if`/`else`, with a byte copy
//! of it that one arm reads, weighted by scopes. `variants` answers `None` (`ni`) where Python raises (`integer` of a
//! mask is `None`).
use super::csource::strip;
use super::escape;
use super::integer_repair_support::{edit, integer, locals_for, refs, view, Decl, IDENT, INTEGER, NUMBER};
use super::local_web_split::blocks_of;
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "shared_index_byte_copy";
const LIMIT: usize = 4;
const SCOPES: [usize; 2] = [2, 3];
const WIDE: [&str; 10] = ["s32", "u32", "int", "unsigned int", "signed int", "long", "short", "s16", "unsigned short", "signed short"];

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn s(x: &[char]) -> String {
    x.iter().collect()
}

fn esc(x: &[char]) -> String {
    s(&escape(x))
}

fn innermost(blocks: &[(usize, usize)], pos: usize) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for &(a, b) in blocks {
        if a < pos && pos < b && best.map_or(true, |x| a > x.0) {
            best = Some((a, b));
        }
    }
    best
}

/// `_statement(clean, at)`.
fn statement(clean: &[char], at: usize) -> Option<(usize, usize)> {
    let mut start: isize = -1;
    for c in [';', '{', '}'] {
        let p = clean[..at.min(clean.len())].iter().rposition(|&x| x == c).map_or(-1, |p| p as isize);
        start = start.max(p);
    }
    let start = (start + 1) as usize;
    let end = clean[at.min(clean.len())..].iter().position(|&c| c == ';')? + at;
    Some((start, end + 1))
}

/// `_wrap(text, indent, scopes)`.
fn wrap(text: &[char], indent: &[char], scopes: usize) -> Text {
    let mut out = indent.to_vec();
    for _ in 0..scopes {
        out.extend(t("do { "));
    }
    out.extend_from_slice(strip(text));
    for _ in 0..scopes {
        out.extend(t(" } while (0);"));
    }
    out
}

struct Found {
    var: Text,
    end: usize,
    indent: Text,
    kstart: usize,
    kend: usize,
    mask: i128,
    decl: Option<Decl>,
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let blocks = blocks_of(clean, part.opening, part.end);
    let decls: Vec<Decl> = locals_for(&part);
    let init = re_m(&format!(r"^([ \t]*)({INTEGER})[ \t]+({IDENT})[ \t]*=[ \t]*([^;{{}}]*&[ \t]*({NUMBER}))[ \t]*;[ \t]*$"));
    let assign = re_m(&format!(r"^([ \t]*)({IDENT})[ \t]*=[ \t]*([^;{{}}]*&[ \t]*({NUMBER}))[ \t]*;[ \t]*$"));
    let mut found: Vec<Found> = vec![];
    for m in finditer(&init, clean, part.opening + 1, part.end) {
        let (ks, ke) = span(&m, 2);
        let mask = integer(group(clean, &m, 5))?;
        found.push(Found { var: group(clean, &m, 3).to_vec(), end: m[1].unwrap(), indent: group(clean, &m, 1).to_vec(), kstart: ks, kend: ke, mask, decl: None });
    }
    for m in finditer(&assign, clean, part.opening + 1, part.end) {
        let var = group(clean, &m, 2);
        // dict semantics: the last declaration of that name
        if let Some(d) = decls.iter().rev().find(|d| d.name(&part) == var) {
            let mask = integer(group(clean, &m, 4))?;
            found.push(Found { var: var.to_vec(), end: m[1].unwrap(), indent: group(clean, &m, 1).to_vec(), kstart: d.type_span.0, kend: d.type_span.1, mask, decl: Some(d.clone()) });
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    let declaration = re(&format!(r"\s*({INTEGER})\s+({IDENT})\s*=\s*([^;{{}}]*)"));
    for f in &found {
        let var = &f.var;
        let copy: Text = { let mut c = var.clone(); c.extend(t("_copy")); c };
        if !(1..=255).contains(&f.mask) || re(&format!(r"\b{}\b", esc(&copy))).search(clean, 0).is_some() {
            continue;
        }
        let word = re(&format!(r"\b{}\b", esc(var)));
        let reads: Vec<usize> = match &f.decl {
            None => {
                let region = slice(clean, f.end, part.end);
                let r: Vec<usize> = word
                    .find_all(region)
                    .iter()
                    .filter(|m| re(r"\s*=(?!=)").match_at(clean, f.end + m[1].unwrap()).is_none())
                    .map(|m| f.end + m[0].unwrap())
                    .collect();
                if re(&format!(r"\b{}\s*(?:=(?!=)|\+\+|--)", esc(var))).search(region, 0).is_some() {
                    continue;
                }
                r
            }
            Some(d) => refs(&part, d).into_iter().filter(|&(a, _)| a > f.end).map(|(a, _)| a).collect(),
        };
        if reads.len() != 2 {
            continue;
        }
        let (Some(first), Some(second)) = (innermost(&blocks, reads[0]), innermost(&blocks, reads[1])) else { continue };
        if first == second || !(first.1 < second.0) || !(first.0 > f.end) || strip(slice(clean, first.1 + 1, second.0)) != t("else").as_slice() {
            continue;
        }
        let (Some(s0), Some(s1)) = (statement(clean, reads[0]), statement(clean, reads[1])) else { continue };
        let spans = [s0, s1];
        for arm in 0..2 {
            let sp = spans[arm];
            let text = &clean[sp.0..sp.1];
            if text.contains(&'{') || text.contains(&'}') || word.find_all(text).len() != 1 {
                continue;
            }
            let raw = &source[sp.0..sp.1];
            let lead: Text = raw.iter().copied().take_while(|&c| py_isspace(c)).collect();
            let body = strip(raw);
            let inner = super::csource::sub(&word, body, &copy);
            let declared = declaration.match_at(&inner, 0);
            for scopes in SCOPES {
                let trimmed: Text = lead.iter().copied().skip_while(|&c| c == '\n').collect();
                let pad: Text = if trimmed.is_empty() { f.indent.clone() } else { trimmed };
                let text_new: Text = if let Some(dm) = &declared {
                    let (g1, g2, g3) = (group(&inner, dm, 1), group(&inner, dm, 2), group(&inner, dm, 3));
                    let mut o = t("\n");
                    o.extend_from_slice(&pad);
                    o.extend_from_slice(g1);
                    o.push(' ');
                    o.extend_from_slice(g2);
                    o.extend(t(";\n"));
                    let mut stmt = g2.to_vec();
                    stmt.extend(t(" = "));
                    stmt.extend_from_slice(strip(g3));
                    stmt.push(';');
                    o.extend(wrap(&stmt, &pad, scopes));
                    o
                } else {
                    let mut o = t("\n");
                    o.extend(wrap(&inner, &pad, scopes));
                    o
                };
                let mut edits = vec![(sp.0, sp.1, text_new)];
                let mut line = t("\n");
                line.extend_from_slice(&f.indent);
                if f.decl.is_none() {
                    line.extend(t("u8 "));
                    line.extend_from_slice(&copy);
                    line.extend(t(" = "));
                } else {
                    line.extend_from_slice(&copy);
                    line.extend(t(" = "));
                }
                line.extend_from_slice(var);
                line.push(';');
                edits.push((f.end, f.end, line));
                if let Some(d) = &f.decl {
                    let at = clean[d.end.min(clean.len())..].iter().position(|&c| c == ';').map_or(0, |p| p + d.end + 1);
                    let mut l = t("\n    u8 ");
                    l.extend_from_slice(&copy);
                    l.push(';');
                    edits.push((at, at, l));
                }
                let kind = s(&source[f.kstart..f.kend]);
                if WIDE.contains(&kind.as_str()) {
                    edits.push((f.kstart, f.kend, t("u16")));
                }
                out.push((FAMILY.to_string(), edit(source, &edits)));
                if out.len() == LIMIT {
                    return Some(out);
                }
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fs, text, tuple};
    match name {
        "shared_index_byte_copy.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, x)| tuple(&[fs(&t(f)), fs(x)])))
        }
        _ => None,
    }
}
