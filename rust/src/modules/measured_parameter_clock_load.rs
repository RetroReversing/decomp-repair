//! measured_parameter_clock_load.py: stage a measured clock load before an independent parameter delay load.
//! Domain: `rows` are (marker, target, candidate) triples of str. A number that Python's `int(x, 0)` refuses (a decimal
//! with a leading zero) or that does not fit 128 bits answers `None` (keep the Python), when the comparison reaches it.

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::wave3_m_util::int0;
use super::{cs, escape};

type Text = Vec<char>;
pub type Row = (Text, Text, Text);

const NUM: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

/// `' '.join(line.split())` of each non-empty line, joined by newlines.
pub fn collapsed(lines: impl Iterator<Item = Text>) -> Text {
    let mut out: Text = vec![];
    let mut first = true;
    for line in lines.filter(|l| !l.is_empty()) {
        if !first { out.push('\n'); }
        first = false;
        let mut words = line.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty());
        if let Some(w) = words.next() { out.extend_from_slice(w); }
        for w in words { out.push(' '); out.extend_from_slice(w); }
    }
    out
}

/// `int(x, 0)`; `None` when Python raises or the value is beyond 128 bits.
pub fn int_of(t: &[char]) -> Option<u128> { int0(t).ok().flatten() }

/// `variants(source, name, header, rows)`; `None` is "keep the Python".
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let target = collapsed(rows.iter().map(|r| r.1.clone()));
    let candidate = collapsed(rows.iter().map(|r| r.2.clone()));
    let tr = re(&format!(
        r"lw \$v0, (?P<unit>{NUM})\(\$s1\)\nlw \$v1, (?P<clock>{NUM})\(\$a0\)\nlw \$a2, (?P<delay>{NUM})\(\$v0\)\nmove \$a1, \$s3\naddiu \$v0, \$zero, (?P<kind>{NUM})\nsh \$v0, (?P<field>{NUM})\(\$s0\)"
    ));
    let cr = re(&format!(
        r"lw \$v0, (?P<unit>{NUM})\(\$s1\)\nlw \$a2, (?P<delay>{NUM})\(\$v0\)\nmove \$a1, \$s3\naddiu \$v0, \$zero, (?P<kind>{NUM})\nsh \$v0, (?P<field>{NUM})\(\$s0\)\nlw \$v1, (?P<clock>{NUM})\(\$a0\)"
    ));
    let (Some(t), Some(c)) = (tr.search(&target, 0), cr.search(&candidate, 0)) else { return none };
    for k in ["unit", "clock", "delay", "kind", "field"] {
        if int_of(group(&target, &t, tr.names[k]))? != int_of(group(&candidate, &c, cr.names[k]))? { return none; }
    }
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() { return none; }
    let pattern = re(&format!(
        r"(?P<delayvar>{IDENT})\s*=\s*M2C_FIELD\(\s*M2C_FIELD\(\s*(?P<voice>{IDENT})\s*,\s*void\s*\*\*\s*,\s*(?P<unit>{NUM})\s*\)\s*,\s*s32\s*\*\s*,\s*(?P<delay>{NUM})\s*\)\s*;\s*M2C_FIELD\(\s*(?P<param>{IDENT})\s*,\s*s16\s*\*\s*,\s*(?P<field>{NUM})\s*\)\s*=\s*(?P<kind>{NUM})\s*;\s*M2C_FIELD\(\s*(?P=param)\s*,\s*s32\s*\*\s*,\s*{NUM}\s*\)\s*=\s*\(s32\)\s*\(\s*(?P<read>M2C_FIELD\(\s*(?P<owner>{IDENT})\s*,\s*s32\s*\*\s*,\s*(?P<clock>{NUM})\s*\))\s*\+\s*(?P=delayvar)\s*\)\s*;"
    ));
    let body = part.body();
    let hits = finditer(&pattern, body, 0, body.len());
    if hits.len() != 1 { return none; }
    let m = &hits[0];
    let n = |k: &str| pattern.names[k];
    for k in ["unit", "clock", "delay", "kind", "field"] {
        if int_of(group(body, m, n(k)))? != int_of(group(&target, &t, tr.names[k]))? { return none; }
    }
    let (voice, owner, param, delayvar) = (group(body, m, n("voice")), group(body, m, n("owner")), group(body, m, n("param")), group(body, m, n("delayvar")));
    let mut distinct = vec![voice, owner, param, delayvar];
    distinct.sort();
    distinct.dedup();
    if distinct.len() != 4 { return none; }
    if re(&format!(r"\bs32\s+{}\s*;", esc(delayvar))).search(body, 0).is_none() { return none; }
    let signature = &part.clean[..part.opening];
    for k in [voice, owner] {
        if re(&format!(r"\bvoid\s*\*\s*{}\b", esc(k))).search(signature, 0).is_none() { return none; }
    }
    let tmp = "__repair_clock";
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re(&format!(r"\b{tmp}\b")).search(&context, 0).is_some() { return none; }
    for x in [voice, owner, param, delayvar] {
        if re_m(&format!(r"^\s*#\s*define\s+{}\b", esc(x))).search(&context, 0).is_some() { return none; }
    }
    let (ms, me) = (m[0].unwrap(), m[1].unwrap());
    let start = part.opening + 1;
    let original = &source[(start + ms).min(source.len())..(start + me).min(source.len())];
    let has = |p: &str| { let p = cs(p); original.windows(p.len()).any(|w| w == &p[..]) };
    if has("/*") || has("//") || has("#") { return none; }
    let (rs, re_) = span(m, n("read"));
    let mut stage = cs(tmp);
    stage.extend(cs(" = "));
    stage.extend_from_slice(&body[rs..re_]);
    stage.extend(cs(";\n            "));
    let mut decl = cs("\n    s32 ");
    decl.extend(cs(tmp));
    decl.push(';');
    Some(vec![("measured_parameter_clock_load".to_string(), edit(source, &[
        (start, start, decl),
        (start + ms, start + ms, stage),
        (start + rs, start + re_, cs(tmp)),
    ]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_parameter_clock_load.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
