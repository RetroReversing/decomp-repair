//! stored_compare_repairs.py: a condition that tests a value just stored, rewritten to read the stored memory. Complete for every argument.
use super::integer_repair_support::view;
use super::line_scan::{apply, lines, mentions};
use super::wave3_m_util::{fullmatch, grp, sub};
use super::{cs, escape, rx};

type Text = Vec<char>;

const FAMILY: &str = "stored_value_compare";

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = lines(&part, source);
    let mut out = vec![];
    for i in 0..body.len().saturating_sub(2) {
        let (first, store, test) = (&body[i], &body[i + 1], &body[i + 2]);
        let Some(made) = fullmatch(&[&cs(r"([A-Za-z_]\w*) = [^;]*;")], 0, first.stripped()) else { continue };
        let Some(stored) = fullmatch(&[&cs(r"(\*\(.*\)) = ([A-Za-z_]\w*);")], 0, store.stripped()) else { continue };
        let (t, t2) = (grp(first.stripped(), &made, 1).unwrap(), grp(store.stripped(), &stored, 2).unwrap());
        if t != t2 || !test.stripped().starts_with(&cs("if (")) {
            continue;
        }
        let mem = grp(store.stripped(), &stored, 1).unwrap();
        if !mentions(&test.text, t) || mentions(mem, t) {
            continue;
        }
        let mut memory = vec!['('];
        memory.extend_from_slice(mem);
        memory.push(')');
        let pattern = rx(&[&cs(r"(?<![\w.>])"), &escape(t), &cs(r"\b")], 0);
        let text = sub(&pattern, &memory, &test.source, 0);
        out.push((FAMILY.to_string(), apply(source, &[(test.start, test.start + test.source.len(), text)])));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_compare_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
