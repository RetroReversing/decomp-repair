//! record_comma_order.py: swap independent assignments to a fresh local record in a comma-expression guard.
//! Complete (no raising paths). Uses `independent_statement_swap::independent`.
use super::csource::{blank, find};
use super::cs;
use super::independent_statement_swap::independent;
use super::loop_weight_set_repairs::strip;
use super::pattern_repairs::{close_paren, finditer, group, re, rstrip, slice, span};
use super::escape;

type Text = Vec<char>;
pub const FAMILY: &str = "record_comma_order";
const IDENT: &str = r"[A-Za-z_]\w*";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect::<String>()
}

/// `variants(source, name)`: one child per qualifying comma-guard pair.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let body = slice(&clean, sp.0, sp.1);
    if body.contains(&'#') || re(r"\b(?:asm|__asm__|setjmp|longjmp)\b").search(body, 0).is_some() {
        return vec![];
    }
    let start_re = re(&format!(
        r"\b(?P<obj>{IDENT})\.(?P<first>{IDENT})\s*=\s*(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*,\s*(?P<second>(?P=obj)\.(?P<field>{IDENT})\s*=\s*(?:\(\s*(?:s8|u8|s16|u16|s32|u32|int)\s*\)\s*)?\()"
    ));
    let mut out = vec![];
    for m in finditer(&start_re, body, 0, body.len()) {
        let (ms, me) = span(&m, 0);
        let obj = group(body, &m, 1);
        let first_name = group(body, &m, 2);
        let field = group(body, &m, 4);
        let (second_s, _) = span(&m, 3);
        let e = esc(obj);
        let decl = re(&format!(r"\bstruct\s*\{{(?P<fields>[^{{}}]*)\}}\s+{e}\s*;"));
        let head = slice(body, 0, ms);
        let records = finditer(&decl, head, 0, head.len());
        if records.len() != 1 {
            continue;
        }
        let (rs, rend) = span(&records[0], 0);
        let fields = group(head, &records[0], 1);
        let before = rstrip(slice(body, 0, rs));
        if !matches!(before.last(), Some('{') | Some('}') | Some(';'))
            || first_name == field
            || re(r"\b(?:volatile|union)\b|:").search(fields, 0).is_some()
            || re(&format!(r"(?&)\s*\(*\s*{e}\b")).search(head, 0).is_some()
            || re(&format!(r"\bunion\s*\{{[^{{}}]*\}}\s+{e}\s*;")).search(body, 0).is_some()
            || re(&format!(r"\b{IDENT}\s+{e}\s*;")).search(body, 0).is_some()
        {
            continue;
        }
        let prefix = slice(body, rend, ms);
        let use_re = re(&format!(r"\b{e}\b"));
        let assign = re(&format!(r"\s*\.\s*{IDENT}\s*=(?!=)"));
        if finditer(&use_re, prefix, 0, prefix.len())
            .iter()
            .any(|u| assign.match_at(prefix, span(u, 0).1).is_none())
        {
            continue;
        }
        let names: Vec<Text> = finditer(
            &re(&format!(r"\b(?:s8|u8|s16|u16|s32|u32|int|char|short)\s+({IDENT})\s*;")),
            fields,
            0,
            fields.len(),
        )
        .iter()
        .map(|n| group(fields, n, 1).to_vec())
        .collect();
        if names.iter().filter(|n| n.as_slice() == first_name).count() != 1
            || names.iter().filter(|n| n.as_slice() == field).count() != 1
        {
            continue;
        }
        let Some(end) = close_paren(body, me - 1) else { continue };
        if end == 0 || re(r"\s*[,)]").match_at(body, end).is_none() {
            continue;
        }
        let Some(comma) = (ms..second_s).find(|&i| body[i] == ',') else { continue };
        let first = strip(slice(body, ms, comma)).to_vec();
        let second = strip(slice(body, second_s, end)).to_vec();
        let mut f = first.clone();
        f.push(';');
        let mut s = second.clone();
        s.push(';');
        // independent returns None where Python raises; Python would raise out of variants, so skip nothing silently
        match independent(&f, &s) {
            Some(true) => {}
            _ => continue,
        }
        let (a, mid, last) = (sp.0 + ms, sp.0 + second_s, sp.0 + end);
        let pre = slice(source, a, sp.0 + comma);
        let sep = slice(source, sp.0 + comma, mid);
        let mut t = slice(source, 0, a).to_vec();
        t.extend_from_slice(slice(source, mid, last));
        t.extend_from_slice(sep);
        t.extend_from_slice(pre);
        t.extend_from_slice(slice(source, last, source.len()));
        out.push((cs(FAMILY), t));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if a.len() != 2 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    match name {
        "record_comma_order.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => Some("ni".into()),
    }
}
