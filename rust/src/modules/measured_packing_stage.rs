//! measured_packing_stage.py: stage an accumulator multiply around an independent packing-loop counter.
//! Domain: `rows` are (marker, left, right) triples. `None` (`ni`, keep the Python): a literal factor that Python's
//! `int(factor, 0)` rejects (a decimal with a leading zero).
use super::cs;
use super::escape;
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::wave3_m_util::int0;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Row = (Text, Text, Text);

const REG: &str = r"\$[a-z0-9]+";

/// `' '.join(text.split())`.
fn squash(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut word = false;
    let mut pending = false;
    for &c in t {
        if py_isspace(c) {
            if word {
                pending = true;
            }
        } else {
            if pending {
                out.push(' ');
            }
            pending = false;
            word = true;
            out.push(c);
        }
    }
    out
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, header, rows)`; `None`: keep the Python (see the module note).
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let target: Text = rows.iter().filter(|r| !r.1.is_empty()).map(|r| squash(&r.1)).collect::<Vec<_>>().join(&'\n');
    let candidate: Text = rows.iter().filter(|r| !r.2.is_empty()).map(|r| squash(&r.2)).collect::<Vec<_>>().join(&'\n');
    let t_re = re(&format!(r"lbu ({REG}), [^\n]+\nsll ({REG}), \2, ([1-9][0-9]*)\naddiu ({REG}), \4, 1\nor \2, \2, \1"));
    let c_re = re(&format!(r"lbu ({REG}), [^\n]+\naddiu ({REG}), \2, 1\nsll ({REG}), ({REG}), ([1-9][0-9]*)\nor \4, \3, \1"));
    let (Some(t), Some(c)) = (t_re.search(&target, 0), c_re.search(&candidate, 0)) else { return none };
    let (t_shift, t_acc) = (group(&target, &t, 3), group(&target, &t, 2));
    let (c_shift, c_acc) = (group(&candidate, &c, 5), group(&candidate, &c, 4));
    if t_shift != c_shift || t_acc != c_acc {
        return none;
    }
    let shift: i64 = st(t_shift).parse().unwrap_or(i64::MAX);
    if !(1..=30).contains(&shift) {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let locals = locals_for(&part);
    let local_type = |n: &[char]| locals.iter().rev().find(|d| d.name(&part) == n).map(|d| d.type_(&part).to_vec());
    let body = part.body().to_vec();
    let pattern = re(&format!(
        r"({IDENT})\s*\+=\s*1\s*;\s*({IDENT})\s*=\s*\(\s*\2\s*\*\s*(0[xX][0-9a-fA-F]+|[0-9]+)\s*\)\s*\|\s*({IDENT})\s*;"
    ));
    let mut result = vec![];
    let context: Text = [source, &['\n'][..], header].concat();
    for m in finditer(&pattern, &body, 0, body.len()) {
        let (counter, acc, factor, byte) = (group(&body, &m, 1), group(&body, &m, 2), group(&body, &m, 3), group(&body, &m, 4));
        let distinct = counter != acc && counter != byte && acc != byte;
        if !distinct
            || local_type(counter).as_deref() != Some(&cs("s32")[..])
            || local_type(acc).as_deref() != Some(&cs("s32")[..])
            || local_type(byte).as_deref() != Some(&cs("u8")[..])
        {
            continue;
        }
        let value = int0(factor).ok()?;
        if value != Some(1u128 << shift) {
            continue;
        }
        let defined = |n: &[char]| {
            re_m(&format!(r"^\s*#\s*define\s+{}\b", escape(n).iter().collect::<String>())).search(&context, 0).is_some()
        };
        if defined(counter) || defined(acc) || defined(byte) {
            continue;
        }
        let (m_s, m_e) = span(&m, 0);
        let original = slice(source, part.opening + 1 + m_s, part.opening + 1 + m_e);
        if original.windows(2).any(|w| w == ['/', '*'] || w == ['/', '/']) {
            continue;
        }
        let (a, c_, b) = (st(acc), st(counter), st(byte));
        let replacement = cs(&format!("{a} = {a} * {};\n        {c_} += 1;\n        {a} |= {b};", st(factor)));
        result.push(("measured_packing_stage".to_string(), edit(source, &[(part.opening + 1 + m_s, part.opening + 1 + m_e, replacement)])));
    }
    result.truncate(1);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_packing_stage.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
