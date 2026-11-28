//! measured_ido_byte_cursor.py: recover a byte-count cursor from IDO's measured send loop.
//! Domain: `rows` are (marker, target, candidate) triples of str; a hexadecimal digit Python's `int` accepts that is not
//! ASCII (inside `normalized_integer_lines`) answers `None` (keep the Python).
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);

const FAMILY: &str = "measured_ido_byte_cursor";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn joined(rows: &[Row], side: usize) -> Option<Text> {
    let lines: Vec<Text> = rows.iter().map(|r| if side == 1 { r.1.clone() } else { r.2.clone() }).filter(|l| !l.is_empty()).collect();
    let lines = normalized_integer_lines(&lines)?;
    let mut out: Text = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    Some(out)
}

/// `variants(source, name, header, rows)`: `[(family, source)]`; `None` is "keep the Python".
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(Text, Text)>> {
    let none = Some(vec![]);
    if !(30..=55).contains(&rows.len()) {
        return none;
    }
    let (target, candidate) = (joined(rows, 1)?, joined(rows, 2)?);
    let witness_re = re(&format!(
        r"lw \$t2, (?P<count>\d+)\(\$sp\)\nlw \$t1, (?P<ptr>\d+)\(\$sp\)\nlw \$t3, (?P<size>\d+)\(\$sp\)\naddiu \$a2, \$zero, 8\naddu \$a0, \$t1, \$t2\njal (?P<callee>{IDENT})\nsubu \$a1, \$t3, \$t2"
    ));
    let cand_re = re(r"sll \$t2, \$t1, 2\nsubu \$t2, \$t2, \$t1\nsll \$t2, \$t2, 2\naddiu \$a2, \$zero, 8\naddu \$a0, \$t2, \$t3\n");
    let Some(witness) = witness_re.search(&target, 0) else { return none };
    if cand_re.search(&candidate, 0).is_none() {
        return none;
    }
    let callee = group(&target, &witness, witness_re.names["callee"]);
    let Some(mut part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return none };
    if end == 0 || re(r"\b(?:volatile|asm|__asm__|__LINE__)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    part.end = end;
    let sig = re(&format!(
        r"\bvoid\s+{}\s*\(\s*(?P<type>{IDENT})\s*\*\s*(?P<arg>{IDENT})\s*,\s*s32\s+(?P<size>{IDENT})\s*,\s*s32\s+{IDENT}\s*\)\s*$",
        st(&escape(name))
    ));
    let Some(sm) = sig.search(slice(&part.clean, 0, part.opening), 0) else { return none };
    let head = slice(&part.clean, 0, part.opening);
    let (ty, arg, size) = (group(head, &sm, sig.names["type"]), group(head, &sm, sig.names["arg"]), group(head, &sm, sig.names["size"]));
    let body = part.body();
    let decl_re = re(&format!(r"\b{}\s*\*\s*(?P<cursor>{IDENT})\s*;", st(&escape(ty))));
    let decls = finditer(&decl_re, body, 0, body.len());
    if decls.len() != 1 {
        return none;
    }
    let decl = &decls[0];
    let cursor = group(body, decl, decl_re.names["cursor"]);
    let ecur = st(&escape(cursor));
    let assign_re = re(&format!(r"\b{ecur}\s*=\s*{}\s*;", st(&escape(arg))));
    let assignments = assign_re.find_all(body);
    let call_re = re(&format!(
        r"\b{}\s*\(\s*{ecur}\s*\+\s*(?P<count>{IDENT})\s*,\s*{}\s*-\s*(?P=count)\s*,\s*8\s*\)",
        st(&escape(callee)),
        st(&escape(size))
    ));
    let Some(call) = call_re.search(body, 0) else { return none };
    let count = group(body, &call, call_re.names["count"]);
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if assignments.len() != 1
        || re(&format!(r"\b{ecur}\b")).find_all(body).len() != 3
        || re(&format!(r"\bu32\s+{}\s*;", st(&escape(count)))).search(body, 0).is_none()
        || re_m(&format!(r"^\s*#\s*(?:define|undef)\s+(?:{ecur}|{})\b", st(&escape(ty)))).search(&context, 0).is_some()
    {
        return none;
    }
    let original = slice(source, part.opening + 1, part.end - 1);
    if ["/*", "//", "#"].iter().any(|p| super::pattern_repairs::contains(original, p)) {
        return none;
    }
    let start = part.opening + 1;
    let assign = &assignments[0];
    let (ds, de) = span(decl, 0);
    let (as_, ae) = span(assign, 0);
    let fixed = edit(
        source,
        &[
            (start + ds, start + de, cs(&format!("char *{};", st(cursor)))),
            (start + as_, start + ae, cs(&format!("{} = (char *) {};", st(cursor), st(arg)))),
        ],
    );
    Some(vec![(cs(FAMILY), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_ido_byte_cursor.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
