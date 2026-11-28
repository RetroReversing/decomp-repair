//! dispatch_byte_local.py: an opcode byte read once into a `u8` local, then tested and switched on.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;

const FAMILY: &str = "dispatch_byte_local";
const NAME: &str = "op";
const COMPARE: &str = r"(?:==|!=|<=|>=|<|>)";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

type Text = Vec<char>;

fn byte() -> String {
    format!(r"(?:\*\s*{IDENT}|{IDENT}\s*\[\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*\])")
}

fn squeeze(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_bytes_pointer(clean, expression)`: the pointer's name and its declared type, when found.
fn bytes_pointer(clean: &[char], expression: &[char]) -> (Text, Option<Text>) {
    let m = re(IDENT).search(expression, 0).unwrap();
    let pointer = group(expression, &m, 0).to_vec();
    let rx = re_m(&format!(r"(?:^|[(,])\s*(?:register\s+|const\s+)*((?:unsigned\s+)?\w+)\s*\*\s*{}\b", esc(&pointer)));
    let declared = rx.search(clean, 0).map(|d| group(clean, &d, 1).to_vec());
    (pointer, declared)
}

fn fresh(clean: &[char]) -> Text {
    let mut name = cs(NAME);
    while re(&format!(r"\b{}\b", name.iter().collect::<String>())).search(clean, 0).is_some() {
        name.push('_');
    }
    name
}

struct Found {
    goto_form: bool,
    test: Vec<Option<usize>>, // spans relative to the body
    low: usize,
    high: usize,
    kind: Option<Text>,
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (base, end) = (part.opening + 1, part.end - 1);
    let body = slice(clean, base, end);
    if re(r"\bvolatile\b").search(body, 0).is_some() {
        return vec![];
    }
    let b = byte();
    let mut found: Vec<Found> = vec![];
    let test_rx = re(&format!(r"\bif\s*\(\s*({b})\s*({COMPARE})\s*({NUMBER})\s*\)\s*{{"));
    let ptr_write = re(r"\w\s*\[[^\]]*\]\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|\*[^;=]*(?:[-+*/|&^]|<<|>>)?=(?!=)|\(");
    let goto_rx = re(r"\bgoto\s+(\w+)\s*;\s*$");
    for test in finditer(&test_rx, body, 0, body.len()) {
        let expression = squeeze(group(body, &test, 1));
        let brace = base + span(&test, 0).1 - 1;
        let Some(stop) = close(clean, brace, '{', '}') else { continue };
        let inner = slice(clean, brace + 1, stop - 1);
        let Some(goto) = goto_rx.search(inner, 0) else { continue };
        let (pointer, kind) = bytes_pointer(clean, &expression);
        let p = esc(&pointer);
        let writes = re(&format!(
            r"(?<![\w.>*]){p}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{p}|{p}\s*(?:\+\+|--)"
        ));
        if ptr_write.search(&inner[..span(&goto, 0).0], 0).is_some() || writes.search(inner, 0).is_some() {
            continue;
        }
        let target = group(inner, &goto, 1);
        let label_rx = re(&format!(r"(?<![\w.>]){}\s*:\s*switch\s*\(\s*({b})\s*\)", esc(target)));
        let Some(label) = label_rx.search(body, 0) else { continue };
        if squeeze(group(body, &label, 1)) != expression {
            continue;
        }
        let (ls, le) = span(&label, 1);
        found.push(Found { goto_form: true, test, low: base + ls, high: base + le, kind });
    }
    let while_rx = re(&format!(r"\bwhile\s*\(\s*({b})\s*({COMPARE})\s*({NUMBER})\s*\)\s*{{\s*switch\s*\(\s*({b})\s*\)"));
    for test in finditer(&while_rx, body, 0, body.len()) {
        let expression = squeeze(group(body, &test, 1));
        if squeeze(group(body, &test, 4)) == expression {
            let (s4, e4) = span(&test, 4);
            let kind = bytes_pointer(clean, &expression).1;
            found.push(Found { goto_form: false, test, low: base + s4, high: base + e4, kind });
        }
    }
    let mut out = vec![];
    for f in found {
        let local = fresh(clean);
        let Some(kind) = f.kind else { continue };
        let k: String = kind.iter().collect();
        if !["u8", "unsigned char", "char", "s8", "signed char"].contains(&k.as_str()) {
            continue;
        }
        let declared = if k == "u8" || k == "unsigned char" { "u8" } else { "s8" };
        let mut edits: Vec<Edit> = vec![(f.low, f.high, local.clone())];
        let (t1s, t1e) = span(&f.test, 1);
        let t1: Text = body[t1s..t1e].to_vec();
        if f.goto_form {
            let at = base + span(&f.test, 0).0;
            let line = (source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)) as usize;
            let seg = &source[line..at];
            let pad: Text = if seg.iter().all(|&c| py_isspace(c)) { seg.to_vec() } else { vec![] };
            let mut ins = local.clone();
            ins.extend(cs(" = "));
            ins.extend_from_slice(&t1);
            ins.extend(cs(";\n"));
            ins.extend(pad);
            edits.push((at, at, ins));
            edits.push((base + t1s, base + t1e, local.clone()));
        } else {
            let (_, t3e) = span(&f.test, 3);
            let mut r = vec!['('];
            r.extend_from_slice(&local);
            r.extend(cs(" = "));
            r.extend_from_slice(&t1);
            r.extend(cs(") "));
            r.extend_from_slice(group(body, &f.test, 2));
            r.push(' ');
            r.extend_from_slice(group(body, &f.test, 3));
            edits.push((base + t1s, base + t3e, r));
        }
        let mut first = base;
        while first < clean.len() && py_isspace(clean[first]) {
            first += 1;
        }
        let ls = source[..first].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let lead: Text = source[ls..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let indent: Text = if lead.is_empty() { cs("  ") } else { lead };
        let mut ins = cs(declared);
        ins.push(' ');
        ins.extend_from_slice(&local);
        ins.extend(cs(";\n"));
        ins.extend(indent);
        edits.push((first, first, ins));
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dispatch_byte_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
