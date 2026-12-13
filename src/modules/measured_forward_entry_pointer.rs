//! measured_forward_entry_pointer.py: forward an incoming pointer when the target proves it reaches a call unchanged.
//! Public: [`variants`]`(source, name, header, rows, asm)`; `rows` are `(tag, left, right)`. `None` (`ni`) only where the
//! Python raises or reads text this port does not (`normalized_integer_lines` with a non-ASCII hex digit, or the
//! entry-path walk's own failures).
use super::csource::{blank, find};
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::passthrough_argument_repairs::entry_a0_reaches;
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header, rows, asm)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = normalized_integer_lines(&lefts)?.join(&'\n');
    let callees = finditer(&re(&format!(r"\bjal ({IDENT})\b")), &target, 0, target.len());
    if callees.len() != 1 {
        return none;
    }
    let callee = group(&target, &callees[0], 1).to_vec();
    if callee == name || !entry_a0_reaches(asm, &callee, &[]).ok()? || find(source, &callee).is_some() {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    let c = e(&callee);
    if re(&format!(r"\b{c}\s*\(")).search(&blank(header), 0).is_some() {
        return none;
    }
    let before = slice(&part.clean, 0, part.opening);
    let n = e(name);
    let Some(sig) = re(&format!(r"\b(?:void|s32|u32)\s+{n}\s*\(\s*void\s*\*\s*({IDENT})(?:\s*,\s*[^()]*)?\)\s*$")).search(before, 0) else {
        return none;
    };
    let arg = group(before, &sig, 1).to_vec();
    let a = e(&arg);
    let body = part.body();
    if re(&format!(r"(?&)\s*{a}\b|(?:\+\+|--)\s*{a}\b|\b{a}\s*(?:[+*/&|^-]?=(?!=)|\+\+|--)")).search(body, 0).is_some() {
        return none;
    }
    let mut ctx = source.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(header);
    let macros: BTreeSet<Text> = finditer(&re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")), &ctx, 0, ctx.len())
        .iter()
        .map(|m| group(&ctx, m, 1).to_vec())
        .collect();
    if [&arg, &callee, &name.to_vec()].iter().any(|x| macros.contains(*x)) {
        return none;
    }
    let protos = finditer(
        &re_m(&format!(r"^\s*(?:extern\s+)?(?:void|s32|u32|M2C_UNK)\s+{c}\s*\(\s*(s32|u32|M2C_UNK)\s*\)\s*;")),
        before,
        0,
        before.len(),
    );
    let mut outside = before.to_vec();
    outside.extend_from_slice(super::pattern_repairs::slice_from(&part.clean, part.end));
    let call_re = re(&format!(r"\b{c}\s*\("));
    if protos.len() != 1 || finditer(&call_re, &outside, 0, outside.len()).len() != 1 {
        return none;
    }
    let calls = finditer(&re(&format!(r"\b{c}\s*\(\s*({NUMBER})\s*\)")), body, 0, body.len());
    if calls.len() != 1 || finditer(&call_re, body, 0, body.len()).len() != 1 {
        return none;
    }
    let start = part.opening + 1;
    let (ts, te) = span(&protos[0], 1);
    let (ls, le) = span(&calls[0], 1);
    Some(vec![("measured_forward_entry_pointer".to_string(), edit(source, &[(ts, te, cs("void *")), (start + ls, start + le, arg)]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_forward_entry_pointer.variants" => {
            if a.len() != 5 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &text(a[4])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
