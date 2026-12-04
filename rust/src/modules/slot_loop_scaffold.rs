//! slot_loop_scaffold.py: a slot loop's scaffolding written out as one child. `ni` when pure_inline_literal keeps Python.
use super::{byte_index_local, pointer_index_int_form, pure_inline_literal, volatile_array_plain_repairs};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "slot_loop_scaffold";

fn pick(children: &[(Text, Text)], preferred: &str) -> Option<Text> {
    let p = cs(preferred);
    if let Some((_, t)) = children.iter().find(|(f, _)| *f == p) {
        return Some(t.clone());
    }
    children.first().map(|(_, t)| t.clone())
}

fn step(children: Vec<(String, Text)>) -> Vec<(Text, Text)> {
    children.into_iter().map(|(f, t)| (cs(&f), t)).collect()
}

/// `variants(source, name)`; `None` when pure_inline_literal declines.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut text = source.to_vec();
    let mut fired = 0;
    for k in 0..4 {
        let (children, preferred) = match k {
            0 => (pure_inline_literal::variants(&text, name)?, "pure_inline_literal"),
            1 => (volatile_array_plain_repairs::variants(&text, name), "volatile_array_plain"),
            2 => (step(pointer_index_int_form::variants(&text, name)), "pointer_index_int_form_all"),
            _ => (step(byte_index_local::variants(&text, name)), "byte_index_local"),
        };
        let children: Vec<(Text, Text)> = if k == 1 { children } else { children };
        if let Some(child) = pick(&children, preferred) {
            if child != text {
                text = child;
                fired += 1;
            }
        }
    }
    Some(if fired >= 2 { vec![(FAMILY.to_string(), text)] } else { vec![] })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "slot_loop_scaffold.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
