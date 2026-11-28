//! width_promotion_repairs.py: a narrow return type and the locals that feed it, written as `int`.
use super::csource::sub;
use super::escape;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::cs;

type Text = Vec<char>;

const NARROW: &str = r"(?:u8|s8|u16|s16|unsigned\s+char|signed\s+char|char|unsigned\s+short|short)";
const FAMILY: &str = "width_promotion";

fn squash(t: &[char]) -> Text {
    sub(&re(r"\s+"), t, &cs(" "))
}

/// `variants(source, name)`: `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    // name.split("::")[-1]
    let tail: Text = {
        let mut last = 0;
        let mut i = 0;
        while i + 1 < name.len() {
            if name[i] == ':' && name[i + 1] == ':' {
                last = i + 2;
                i += 2;
            } else {
                i += 1;
            }
        }
        name[last..].to_vec()
    };
    let esc: String = escape(&tail).iter().collect();
    let pat = re(&format!(r"(?m)^({NARROW})(\s+\**\s*{esc}\s*\()"));
    let Some(def) = pat.search(slice(clean, 0, part.opening), 0) else { return vec![] };
    if group(clean, &def, 2).contains(&'*') {
        return vec![];
    }
    let narrow = squash(group(clean, &def, 1));
    let (s1, e1) = span(&def, 1);
    let returned = (s1, e1, cs("int"));
    let region = slice(clean, part.opening + 1, part.end);
    let mut locals: Vec<(usize, usize, Text)> = vec![];
    let lre = re(&format!(r"(?m)^[ \t]+({NARROW})\s+\w+\s*(?:=[^;]*)?;"));
    for d in finditer(&lre, region, 0, region.len()) {
        if squash(group(region, &d, 1)) == narrow {
            let (a, b) = span(&d, 1);
            locals.push((part.opening + 1 + a, part.opening + 1 + b, cs("int")));
        }
    }
    let mut result = vec![(FAMILY.to_string(), edit(source, &[returned.clone()]))];
    if !locals.is_empty() {
        result.push((FAMILY.to_string(), edit(source, &locals)));
        let mut both = vec![returned];
        both.extend(locals);
        result.push((FAMILY.to_string(), edit(source, &both)));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "width_promotion_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
