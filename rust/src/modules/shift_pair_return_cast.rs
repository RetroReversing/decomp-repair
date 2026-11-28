//! shift_pair_return_cast.py: a sign-extending return written as m2c's shift pair, written as the cast it is.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, slice_from, span};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "shift_pair_return_cast";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    let ret_re = re(&format!(r"(?<![\w])return\s+({IDENT})\s*>>\s*(0x10|16|0x18|24)\s*;"));
    for ret in finditer(&ret_re, clean, 0, part.end) {
        if ret[0].unwrap() < part.opening {
            continue;
        }
        let scratch = group(clean, &ret, 1).to_vec();
        let shift = group(clean, &ret, 2).to_vec();
        let (sc, sh) = (esc(&scratch), esc(&shift));
        let region = slice(clean, part.opening, part.end);
        let assign_re = re(&format!(r"[ \t]*(?<![\w.>]){sc}\s*=\s*({IDENT})\s*<<\s*{sh}\s*;[ \t]*\n?"));
        let assigns = finditer(&assign_re, region, 0, region.len());
        if assigns.is_empty() {
            continue;
        }
        let x = group(region, &assigns[0], 1).to_vec();
        if assigns.iter().any(|a| group(region, a, 1) != &x[..]) {
            continue;
        }
        let uses = re(&format!(r"(?<![\w.>]){sc}\b")).find_all(region).len();
        let Some(decl) = re(&format!(r"[ \t]*[A-Za-z_][\w ]*?\b{sc}\s*;[ \t]*\n")).search(region, 0) else { continue };
        if uses != assigns.len() + 2 {
            continue;
        }
        let o = part.opening;
        let mut edits: Vec<(usize, usize, Text)> = assigns.iter().map(|a| (o + a[0].unwrap(), o + a[1].unwrap(), vec![])).collect();
        edits.push((o + decl[0].unwrap(), o + decl[1].unwrap(), vec![]));
        let cast = if shift == cs("0x10") || shift == cs("16") { "s16" } else { "s8" };
        let mut repl = cs(&format!("return ({cast}) "));
        repl.extend_from_slice(&x);
        repl.push(';');
        edits.push((ret[0].unwrap(), ret[1].unwrap(), repl));
        let result = edit(source, &edits);
        if result != source {
            out.push((cs(FAMILY), result));
        }
    }
    let _ = (span, slice_from);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "shift_pair_return_cast.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
