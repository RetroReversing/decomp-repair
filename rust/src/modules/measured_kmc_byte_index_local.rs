//! measured_kmc_byte_index_local.py: narrow a masked index when KMC's target keeps it in the byte argument register.
//!
//! `None` (keep the Python): `normalized_integer_lines` hands over (a hexadecimal digit that is not ASCII).
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, re_m, span};
use super::escape;

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn count(pattern: &str, t: &[char]) -> usize {
    finditer(&re(pattern), t, 0, t.len()).len()
}

/// `variants(source, name, header, rows)`; `rows` are `(marker, target, candidate)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if !(20..=40).contains(&rows.len()) {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let mut changes: Vec<Vec<Text>> = vec![];
    for r in rows.iter().filter(|r| r.0 != [' ']) {
        changes.push(normalized_integer_lines(&[r.1.clone(), r.2.clone()])?);
    }
    let cs = |s: &str| -> Text { s.chars().collect() };
    let has = |a: &str, b: &str| changes.iter().any(|c| c[0] == cs(a) && c[1] == cs(b));
    if !has("", "move $a1, $a0") || !has("andi $a0, $a0, 7", "andi $a0, $a1, 7") || re(r"andi \$v0, \$a1, 255").search(&target, 0).is_none() {
        return none;
    }
    let Some(mut part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return none };
    part.end = end;
    let sig = re(&format!(r"\bs32 {}\(u8 ({IDENT})\)\s*$", esc(name)));
    let Some(signature) = sig.search(&part.clean[..part.opening], 0) else { return none };
    let body = part.body().to_vec();
    if re(r"\bvolatile\b").search(&body, 0).is_some() {
        return none;
    }
    let arg = group(&part.clean, &signature, 1).to_vec();
    let Some(init) = re(&format!(r"\b({IDENT})\s*=\s*{}\s*&\s*7\s*;", esc(&arg))).search(&body, 0) else { return none };
    let local = group(&body, &init, 1).to_vec();
    let el = esc(&local);
    let (init_s, init_e) = span(&init, 0);
    let Some(declaration) = re(&format!(r"\b(s32)\s+{el}\s*;")).search(&body[..init_s], 0) else { return none };
    let after_init = &body[init_e..];
    if count(&format!(r"\b{el}\b"), &body) != 4
        || re(&format!(r"(?:&|\+\+|--)\s*{el}\b")).search(&body, 0).is_some()
        || re(&format!(r"\b{el}\s*(?:[+*/&|^-]?=|\+\+|--)")).search(after_init, 0).is_some()
        || count(&format!(r"\b{el}\s*&\s*0xFF\b"), after_init) != 2
    {
        return none;
    }
    let start = part.opening + 1;
    let (t_s, t_e) = span(&declaration, 1);
    let u8_: Text = cs("u8");
    let fixed = edit(source, &[(start + t_s, start + t_e, u8_.clone())]);
    let mut result = vec![("measured_masked_byte_index".to_string(), fixed)];
    let Some(assignment) = re(&format!(r"\b({IDENT})\s*=\s*{el}\s*&\s*0[xX][fF][fF]\s*;")).search(after_init, 0) else { return Some(result) };
    let copy = group(after_init, &assignment, 1).to_vec();
    let ec = esc(&copy);
    let decls = finditer(&re(&format!(r"\bs32\s+{ec}\s*;")), &body[..init_s], 0, init_s);
    if decls.len() != 1 || copy == local {
        return Some(result);
    }
    let (a_s, a_e) = span(&assignment, 0);
    let (assignment_start, assignment_end) = (init_e + a_s, init_e + a_e);
    let uses = finditer(&re(&format!(r"\b{ec}\b")), &body, 0, body.len());
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let defined = |sym: &Text| re_m(&format!(r"^\s*#\s*define\s+{}\b", esc(sym))).search(&context, 0).is_some();
    if uses.len() < 3
        || [&copy, &local].iter().any(|s| defined(s))
        || re(&format!(r"(?:&|\+\+|--|\.|->)\s*{ec}\b")).search(&body, 0).is_some()
        || re(&format!(r"\b{ec}\s*(?:[+*/&|^-]?=|\+\+|--)")).search(&body[assignment_end..], 0).is_some()
    {
        return Some(result);
    }
    let d_end = decls[0][1].unwrap();
    if uses.iter().any(|h| h[0].unwrap() > d_end && h[0].unwrap() < assignment_start) {
        return Some(result);
    }
    let remaining: Vec<_> = uses.iter().filter(|h| h[0].unwrap() >= assignment_end).collect();
    if remaining.is_empty() {
        return Some(result);
    }
    let mut spans = vec![
        (start + t_s, start + t_e, u8_),
        (start + decls[0][0].unwrap(), start + d_end, vec![]),
        (start + assignment_start, start + assignment_end, vec![]),
    ];
    let mut masked: Text = cs("(");
    masked.extend_from_slice(&local);
    masked.extend(cs(" & 0xFF)"));
    for h in remaining {
        spans.push((start + h[0].unwrap(), start + h[1].unwrap(), masked.clone()));
    }
    result.push(("measured_masked_byte_index_reuse".to_string(), edit(source, &spans)));
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_byte_index_local.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
