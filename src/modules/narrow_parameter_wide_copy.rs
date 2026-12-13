//! narrow_parameter_wide_copy.py: a narrow parameter (`s16 arg0`) written as a word parameter with a narrow local copied
//! from it at the top, the reads that cast it to its own width or narrower kept on the word parameter.
//! Texts are `&[char]`, every index a code-point offset.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::cs;
use crate::scan::py_isspace;

const FAMILY: &str = "narrow_parameter_wide_copy";

type Text = Vec<char>;

pub(crate) fn width(kind: &str) -> Option<u32> {
    Some(match kind {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => 8,
        "s16" | "u16" | "short" | "signed short" | "unsigned short" => 16,
        _ => return None,
    })
}

fn cast_width(kind: &str) -> u32 {
    width(kind).unwrap_or(32)
}

fn normalize(t: &[char]) -> String {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.iter().collect::<String>()).collect::<Vec<_>>().join(" ")
}

/// `_parameters(part)`: `(start, end, name, kind)` of each `type name` parameter.
pub(crate) fn parameters(part: &View) -> Vec<(usize, usize, Text, String)> {
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = re(r"\(([^()]*)\)\s*$").search(head, 0) else { return vec![] };
    let (gs, ge) = span(&sig, 1);
    let inner = &head[gs..ge];
    let stripped = normalize(inner);
    if stripped.is_empty() || stripped == "void" { return vec![]; }
    let piece_re = re(&format!(r"^\s*((?:(?:un)?signed\s+)?(?:char|short|int)|[A-Za-z_]\w*)\s+({IDENT})\s*\Z"));
    let mut found = vec![];
    let mut position = gs;
    for piece in inner.split(|&c| c == ',') {
        if let Some(m) = piece_re.search(piece, 0) {
            let (k0, _) = span(&m, 1);
            let (_, n1) = span(&m, 2);
            found.push((position + k0, position + n1, group(piece, &m, 2).to_vec(), normalize(group(piece, &m, 1))));
        }
        position += piece.len() + 1;
    }
    found
}

fn join(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }

/// One parameter's rewrite: its declaration and the copy at the top (`head`: the declaration's edit, then the text to
/// insert after the body's `{`, at `body_start`), and its reads cast to its own width or narrower (`casts`).
pub(crate) struct ParameterEdit {
    pub declaration: Edit,
    pub body_start: usize,
    pub copy: Text,
    pub casts: Vec<Edit>,
}

/// Every narrow parameter this family can widen, in declaration order.
pub(crate) fn parameter_edits(source: &[char], name: &[char]) -> Vec<ParameterEdit> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__)\b|^\s*#").search(part.body(), 0).is_some() { return vec![]; }
    let cast_re = re(r"\(\s*((?:(?:un)?signed\s+)?(?:char|short|int)|[su](?:8|16|32))\s*\)\s*$");
    let assigned_after = re(r"\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\s*(?:\+\+|--)");
    let pre_inc = re(r"(?:\+\+|--)\s*$");
    let body_start = part.opening + 1;
    let mut out: Vec<ParameterEdit> = vec![];
    for (start, end, param, kind) in parameters(&part) {
        let Some(w) = width(&kind) else { continue };
        let p: String = param.iter().collect();
        if re(&format!(r"\b{p}_in\b")).search(&part.clean, 0).is_some() { continue; }
        let region = slice(&part.clean, body_start, part.end);
        let reads = re(&format!(r"(?<![\w.>]){p}\b")).find_all(region);
        if reads.len() < 2 || re(&format!(r"(?&)\s*{p}\b(?!\s*(?:->|\[))")).search(part.body(), 0).is_some() { continue; }
        let rest = |hit: &Vec<Option<usize>>| slice(&part.clean, body_start + span(hit, 0).1, part.clean.len()).to_vec();
        if reads.iter().any(|hit| assigned_after.match_at(&rest(hit), 0).is_some()
            || pre_inc.search(slice(&part.clean, 0, body_start + span(hit, 0).0), 0).is_some()) { continue; }
        let wide = if kind.starts_with('u') { "u32" } else { "s32" };
        let mut cast_reads: Vec<Edit> = vec![];
        for hit in &reads {
            let (a, b) = span(hit, 0);
            if let Some(c) = cast_re.search(slice(&part.clean, 0, body_start + a), 0) {
                let ty = normalize(group(&part.clean, &c, 1));
                if cast_width(&ty) <= w { cast_reads.push((body_start + a, body_start + b, cs(&format!("{p}_in")))); }
            }
        }
        out.push(ParameterEdit {
            declaration: (start, end, cs(&format!("{wide} {p}_in"))),
            body_start,
            copy: cs(&format!("\n    {kind} {p} = {p}_in;")),
            casts: cast_reads,
        });
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut out: Vec<Text> = vec![];
    for one in parameter_edits(source, name) {
        let head: Vec<Edit> = vec![one.declaration.clone(), (one.body_start, one.body_start, one.copy.clone())];
        if !one.casts.is_empty() {
            let mut all = head.clone();
            all.extend(one.casts.iter().cloned());
            out.push(edit(source, &all));
        }
        out.push(edit(source, &head));
    }
    let mut seen: Vec<Text> = vec![];
    for child in out { if !seen.contains(&child) { seen.push(child); } }
    seen.into_iter().filter(|c| c != source).map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_parameter_wide_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
