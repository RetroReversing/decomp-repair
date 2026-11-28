//! measured_conditional_flag_owner.py: keep a measured global flag owner across a shared conditional update.
//! `resolve` is the Python keyword-only callback (name -> address or None); here a closure. `None` for `resolve` answers `[]`.
//! Domain: an offset that Python's `int(..., 0)` rejects (a decimal with a leading zero) or that exceeds 2^100 makes `variants`
//! answer `None` (keep the Python), when it is reached.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, Edit};
use super::wave3_m_util::{grp, int0, span};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
pub type Row = (Text, Text, Text);

const FAMILY: &str = "measured_conditional_flag_owner";
const NUM: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";

/// `' '.join(text.split())`.
pub fn squeeze(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut in_word = false;
    for &c in t {
        if py_isspace(c) {
            in_word = false;
        } else {
            if !in_word && !out.is_empty() {
                out.push(' ');
            }
            out.push(c);
            in_word = true;
        }
    }
    out
}

/// The rows' left (`side` 0) or right text: each non-empty, whitespace-squeezed, joined by newlines.
pub fn joined(rows: &[Row], side: usize) -> Text {
    let mut out: Text = vec![];
    let mut first = true;
    for r in rows {
        let t = if side == 0 { &r.1 } else { &r.2 };
        if t.is_empty() {
            continue;
        }
        if !first {
            out.push('\n');
        }
        first = false;
        out.extend(squeeze(t));
    }
    out
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `int(text, 0)` for the numbers `NUM` admits; `None`: Python raises or the number is huge.
pub fn num(t: &[char]) -> Option<i128> {
    match int0(t) {
        Ok(Some(v)) if v <= 1u128 << 100 => Some(v as i128),
        _ => None,
    }
}

/// `variants(source, name, header, rows, *, resolve=None)`; `None`: see the domain note at the top.
pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    rows: &[Row],
    resolve: Option<&dyn Fn(&[char]) -> Option<i128>>,
) -> Option<Vec<(Text, Text)>> {
    let none = Some(vec![]);
    let Some(resolve) = resolve else { return none };
    let target = joined(rows, 0);
    let candidate = joined(rows, 1);
    let target_re = re(&format!(
        r"lui \$v1, %hi\((?P<symbol>{IDENT})\)\nlw \$v1, %lo\((?P=symbol)\)\(\$v1\)\nlhu \$v0, (?P<field>{NUM})\(\$v1\)"
    ));
    let target_store = re(&format!(r"andi \$v0, \$v0, {NUM}\nsh \$v0, (?P<field>{NUM})\(\$v1\)"));
    let candidate_store = re(&format!(
        r"andi \$v1, \$v0, {NUM}\nlui \$v0, %hi\((?P<symbol>{IDENT})\)\nlw \$v0, %lo\((?P=symbol)\)\(\$v0\)\nsh \$v1, (?P<field>{NUM})\(\$v0\)"
    ));
    let loads = finditer(&target_re, &target, 0, target.len());
    let (t, c) = (target_store.search(&target, 0), candidate_store.search(&candidate, 0));
    let (Some(t), Some(c)) = (t, c) else { return none };
    if loads.len() != 2 {
        return none;
    }
    let tf = grp(&target, &t, 1).unwrap();
    let sym0 = grp(&target, &loads[0], 1).unwrap();
    if sym0 != grp(&target, &loads[1], 1).unwrap()
        || grp(&candidate, &c, 1).unwrap() != sym0
        || loads.iter().any(|l| grp(&target, l, 2).unwrap() != tf)
        || grp(&candidate, &c, 2).unwrap() != tf
    {
        return none;
    }
    let load_symbol = sym0.to_vec();
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let body = part.body().to_vec();
    let expr = re(&format!(
        r"M2C_FIELD\(\s*&\s*(?P<base>{IDENT})\s*,\s*void\s*\*\*\s*,\s*(?P<offset>{NUM})\s*\)"
    ));
    let hits = finditer(&expr, &body, 0, body.len());
    if hits.len() != 4 {
        return none;
    }
    let key = |h: &Vec<Option<usize>>| (grp(&body, h, 1).unwrap().to_vec(), grp(&body, h, 2).unwrap().to_vec());
    let k0 = key(&hits[0]);
    if hits.iter().any(|h| key(h) != k0) {
        return none;
    }
    let (base, offset) = k0;
    let displacement = num(&offset)?;
    let (Some(origin), Some(address)) = (resolve(&base), resolve(&load_symbol)) else { return none };
    if origin + displacement != address {
        return none;
    }
    let outer = re(&format!(r"if\s*\(\s*{IDENT}\s*!=\s*0\s*\)\s*{{")).search(&body, 0);
    let (h0s, h0e) = span(&hits[0], 0);
    let h0 = body[h0s..h0e].to_vec();
    let guard = re(&format!(
        r"if\s*\(\s*M2C_FIELD\(\s*{}\s*,\s*u16\s*\*\s*,\s*(?P<field>{NUM})\s*\)\s*&\s*{NUM}\s*\)\s*{{",
        esc(&h0)
    ))
    .search(&body, 0);
    let (Some(outer), Some(guard)) = (outer, guard) else { return none };
    let (oe, gs) = (outer[1].unwrap(), guard[0].unwrap());
    if !(oe < h0s && h0s < gs) {
        return none;
    }
    let (gf, tfield) = (num(grp(&body, &guard, 1).unwrap())?, num(tf)?);
    if gf != tfield {
        return none;
    }
    if re(&format!(r"\bgoto\s+{IDENT}\s*;")).find_all(&body).len() != 1 {
        return none;
    }
    if re(&format!(r"\b{IDENT}\s*:\s*M2C_FIELD\(")).search(&body, 0).is_none() {
        return none;
    }
    let tmp = "__repair_flag_owner";
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if re(&format!(r"\b{tmp}\b")).search(&both, 0).is_some() {
        return none;
    }
    if re(&format!(r"(?m)^\s*#\s*define\s+{}\b", esc(&base))).search(&both, 0).is_some() {
        return none;
    }
    let start = part.opening + 1;
    let tmpt = cs(tmp);
    let mut edits: Vec<Edit> = vec![
        (start, start, cs(&format!("\n    void *{tmp};"))),
        (start + oe, start + oe, [cs(&format!("\n        {tmp} = ")), h0.clone(), cs(";")].concat()),
        (start + gs, start + gs, [cs(&format!("{tmp} = ")), h0.clone(), cs(";\n    ")].concat()),
    ];
    for h in &hits {
        let (a, b) = span(h, 0);
        edits.push((start + a, start + b, tmpt.clone()));
    }
    Some(vec![(cs(FAMILY), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_conditional_flag_owner.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            // `resolve` travels as a list of [name, address] pairs (a dict); `none` is no callback.
            let table: Option<Vec<(Text, i128)>> = (a[4] != "none").then(|| {
                items(a[4]).iter().map(|e| { let p = items(e); (text(p[0]), p[1].parse::<i128>().unwrap()) }).collect()
            });
            let f = |n: &[char]| table.as_ref().unwrap().iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, if table.is_some() { Some(&f) } else { None });
            let Some(r) = r else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
