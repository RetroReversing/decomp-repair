//! volatile_local_drop_repairs.py: a `volatile` local declaration with the qualifier removed. Complete for every argument.
use super::integer_repair_support::view;
use super::line_scan::{apply, declaration_end, lines};
use super::pattern_repairs::re;
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "volatile_local_drop";

/// `variants(source, name)`: one child per `volatile` declaration line of the leading declarations.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some(end) = declaration_end(&part) else { return vec![] };
    let pattern = re(r"([ \t]*)volatile[ \t]+");
    let mut out = vec![];
    for line in lines(&part, source) {
        if line.start >= end {
            break;
        }
        if let Some(hit) = pattern.match_at(&line.text, 0) {
            let pre = hit[3].unwrap() - hit[2].unwrap();
            out.push((FAMILY.to_string(), apply(source, &[(line.start + pre, line.start + hit[1].unwrap(), vec![])])));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_local_drop_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
