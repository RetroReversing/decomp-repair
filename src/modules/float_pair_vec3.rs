//! float_pair_vec3.py: a local `f32 pos[2];` declared as `f32 pos[3];` when every use is a literal index 0 or 1.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "float_pair_vec3";
const LIMIT: usize = 4;

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let decl_re = re_m(&format!(r"^[ \t]*(?:f32|float)\s+({IDENT})\s*\[\s*(2)\s*\]\s*;"));
    let mut result = vec![];
    for hit in finditer(&decl_re, &part.clean, part.opening, part.end) {
        let array = group(&part.clean, &hit, 1);
        let esc: String = escape(array).iter().collect();
        let named = re(&format!(r"\b{esc}\b")).find_all(part.body()).len();
        let indexed = re(&format!(r"\b{esc}\s*\[\s*[01]\s*\]")).find_all(part.body()).len();
        if named < 2 || indexed != named - 1 {
            continue;
        }
        let (cs_start, cs_end) = span(&hit, 2);
        let mut child = Vec::with_capacity(source.len());
        child.extend_from_slice(&source[..cs_start]);
        child.push('3');
        child.extend_from_slice(&source[cs_end..]);
        result.push((cs(FAMILY), child));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_pair_vec3.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
