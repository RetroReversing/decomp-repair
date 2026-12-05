//! integer_first_call_address.py: a byte address passed to a call with the integer first (`f(k + base)` as
//! `f((u8 *)(k + (int) base))`), one site per child, at most six.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "integer_first_call_address";
const INTEGER: &str = r"(?:u8|s8|u16|s16|u32|s32|int|short|long|unsigned|size_t)";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `' '.join(text.split())`.
fn squeeze(t: &[char]) -> String {
    st(t).split(|c: char| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// `variants(source, name)`: `[(family, source)]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let pointer_re = re(&format!(r"\b(?P<type>u8|s8|char|unsigned\s+char|signed\s+char)\s*\*\s*(?P<name>{IDENT})\s*[;=,)]"));
    let (ti, ni) = (pointer_re.names["type"], pointer_re.names["name"]);
    // a dict: a later declaration of the same name replaces the type
    let mut pointers: Vec<(Text, String)> = vec![];
    for m in finditer(&pointer_re, clean, 0, part.end) {
        let (n, t) = (group(clean, &m, ni).to_vec(), squeeze(group(clean, &m, ti)));
        match pointers.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = t,
            None => pointers.push((n, t)),
        }
    }
    if pointers.is_empty() {
        return vec![];
    }
    let int_re = re(&format!(r"\b{INTEGER}(?:\s+(?:int|long|short|char))*\s+({IDENT})\s*[;=,)]"));
    let head = &clean[..part.end.min(clean.len())];
    let integers: Vec<Text> = int_re.find_all(head).iter().map(|m| group(head, m, 1).to_vec()).collect();
    let arg_re = re(&format!(r"(?<=[(,])\s*(?P<a>{IDENT})\s*\+\s*(?P<b>{IDENT})\s*(?=[,)])"));
    let (ai, bi) = (arg_re.names["a"], arg_re.names["b"]);
    let lookup = |n: &[char]| pointers.iter().find(|(k, _)| k == n).map(|(_, t)| t.clone());
    let mut out = vec![];
    for hit in finditer(&arg_re, clean, part.opening, part.end) {
        let (a, b) = (group(clean, &hit, ai), group(clean, &hit, bi));
        let (pointer, offset) = if lookup(a).is_some() { (a, b) } else { (b, a) };
        let Some(kind) = lookup(pointer) else { continue };
        if !integers.iter().any(|i| i == offset) || lookup(offset).is_some() {
            continue;
        }
        let text = format!("({kind} *)({} + (int) {})", st(offset), st(pointer));
        out.push((cs(FAMILY), edit(source, &[(span(&hit, ai).0, span(&hit, bi).1, cs(&text))])));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "integer_first_call_address.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
