//! guarded_stage_join.py: collapse a nested guard with a duplicated staged assignment into one `&&` condition.
//!
//! `variants(source, name)` is total on valid `(str, str)` inputs and never returns `None`/`"ni"`.
use super::csource::blank;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{contains, finditer, re};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape, rx};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "guarded_stage_join";

fn split_join_ws(t: &[char]) -> Text {
    let mut out = Text::new();
    let mut in_word = false;
    for &c in t {
        if py_isspace(c) {
            if in_word {
                out.push(' ');
                in_word = false;
            }
        } else {
            out.push(c);
            in_word = true;
        }
    }
    if out.last() == Some(&' ') {
        out.pop();
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if !contains(part.body(), "goto") {
        return vec![];
    }
    let pattern = re(&format!(
        concat!(
            r"(?P<indent>[ \t]*)if\s*\((?P<first>[^{{}};]+)\)\s*\{{\s*(?P<stage>(?P<name>{IDENT})\s*=(?!=)\s*[^{{}};]+;)",
            r"\s*if\s*\((?P<second>[^{{}};]+)\)\s*\{{\s*(?P<leave>(?:return\b[^{{}};]*|goto\s+{IDENT}\s*);)\s*\}}",
            r"\s*goto\s+(?P<label>{IDENT})\s*;\s*\}}\s*(?P<again>{IDENT}\s*=(?!=)\s*[^{{}};]+;)\s*(?P=label)\s*:[ \t]*"
        ),
        IDENT = IDENT
    ));
    let call_re = re(&format!(r"\b{IDENT}\s*\((?!\s*[su](?:8|16|32)\b)"));
    let body_blank = blank(part.body());
    let clean = &part.clean;
    let mut out = vec![];
    for hit in finditer(&pattern, clean, part.opening, part.end) {
        let stage = gn(clean, &hit, &pattern, "stage");
        let again = gn(clean, &hit, &pattern, "again");
        if split_join_ws(&stage) != split_join_ws(&again) {
            continue;
        }
        let local = gn(clean, &hit, &pattern, "name");
        let second_clean = gn(clean, &hit, &pattern, "second");
        let local_re = rx(&[&cs(r"\b"), &escape(&local), &cs(r"\b")], 0);
        if local_re.search(&second_clean, 0).is_some() {
            continue;
        }
        let eq = stage.iter().position(|&c| c == '=').unwrap();
        if call_re.search(&stage[eq + 1..], 0).is_some() {
            continue;
        }

        let label = gn(clean, &hit, &pattern, "label");
        let indent = gn(clean, &hit, &pattern, "indent");
        let (fs, fe) = gspan(&hit, &pattern, "first").unwrap();
        let (ss, se) = gspan(&hit, &pattern, "second").unwrap();
        let (ls, le) = gspan(&hit, &pattern, "leave").unwrap();
        let (as_, ae) = gspan(&hit, &pattern, "again").unwrap();
        let first = &source[fs..fe];
        let second = &source[ss..se];
        let leave = &source[ls..le];
        let keep = &source[as_..ae];

        let goto_re = rx(&[&cs(r"\bgoto\s+"), &escape(&label), &cs(r"\b")], 0);
        let others = goto_re.find_all(&body_blank).len().saturating_sub(1);

        let hit_start = hit[0].unwrap();
        let hit_end = hit[1].unwrap();
        let tail = if source.get(hit_end) == Some(&'\n') {
            &source[hit_end + 1..]
        } else {
            &source[hit_end..]
        };

        let mut variant = Text::new();
        variant.extend_from_slice(&source[..hit_start]);
        variant.extend_from_slice(&indent);
        variant.extend_from_slice(&cs("if (("));
        variant.extend_from_slice(first);
        variant.extend_from_slice(&cs(") && ("));
        variant.extend_from_slice(second);
        variant.extend_from_slice(&cs(")) {\n"));
        variant.extend_from_slice(&indent);
        variant.extend_from_slice(&cs("    "));
        variant.extend_from_slice(leave);
        variant.push('\n');
        variant.extend_from_slice(&indent);
        variant.extend_from_slice(&cs("}\n"));
        variant.extend_from_slice(&indent);
        variant.extend_from_slice(keep);
        variant.push('\n');
        if others != 0 {
            variant.extend_from_slice(&label);
            variant.extend_from_slice(&cs(":\n"));
        }
        variant.extend_from_slice(tail);
        out.push((FAMILY.to_string(), variant));
    }
    out
}

fn is_valid_wire_str(s: &str) -> bool {
    if super::fmt::s(&[]) == "u:" {
        return s.starts_with("u:");
    }
    if s == "-" || s.starts_with("u:") {
        return true;
    }
    if s == "none" || s.starts_with('[') || s.starts_with('(') {
        return false;
    }
    s.split('.').all(|h| !h.is_empty() && u32::from_str_radix(h, 16).ok().and_then(char::from_u32).is_some())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_stage_join.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let res = variants(&text(a[0]), &text(a[1]));
            Some(list(&res, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
