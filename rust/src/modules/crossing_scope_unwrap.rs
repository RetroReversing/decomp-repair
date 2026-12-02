//! crossing_scope_unwrap.py: a `do { } while (0)` holding a label or a `goto` that crosses it, taken off. Complete.
use super::allocation_weight_combination::{unwrap_edit, wrappers, Wrapper};
use super::cs;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, slice, Edit};

type Text = Vec<char>;

const FAMILY: &str = "crossing_scope_unwrap";
const LIMIT: usize = 6;
const DECLARED_TYPES: &str = r"(?:s32|u32|u16|s16|u8|s8|f32|f64|int|char|short|long|float|double|void)";

/// `_crossing(clean, wrapper)` is not None: a label or a goto and nothing its removal could change.
fn crossing(clean: &[char], w: Wrapper) -> bool {
    let body = slice(clean, w.1 + 1, w.2 - 1);
    let label = re(&format!(r"(?:^|[;{{}}])\s*({IDENT})\s*:(?!:)"));
    let has_label = label.find_all(body).iter().any(|m| {
        let g = &body[m[2].unwrap()..m[3].unwrap()];
        g != cs("default").as_slice() && g != cs("case").as_slice()
    });
    if !has_label && re(r"\bgoto\b").search(body, 0).is_none() {
        return false;
    }
    if re(r"\b(?:break|continue|switch|case|default)\b").search(body, 0).is_some() {
        return false;
    }
    re(&format!(r"(?:^|[;{{}}])\s*{DECLARED_TYPES}\b[^;{{}}()]*;")).search(body, 0).is_none()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let groups: Vec<Vec<Edit>> =
        wrappers(clean, part.opening + 1, part.end - 1).into_iter().filter(|w| crossing(clean, *w)).map(unwrap_edit).collect();
    if groups.is_empty() {
        return vec![];
    }
    let mut result: Vec<Text> = groups.iter().take(LIMIT).map(|g| edit(source, g)).collect();
    if groups.len() > 1 {
        let all: Vec<Edit> = groups.iter().flatten().cloned().collect();
        result.push(edit(source, &all));
    }
    let mut out: Vec<(String, Text)> = vec![];
    for text in result {
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((FAMILY.to_string(), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "crossing_scope_unwrap.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
