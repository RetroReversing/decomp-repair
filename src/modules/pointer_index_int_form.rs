//! pointer_index_int_form.py: an element address `p = &base[i];` / `p = base + i;` written as an integer sum so the
//! scaled index is the first operand of the add (`p = (T *) (i * 2 + (s32) base);`).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, re_m, span, IDENT};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "pointer_index_int_form";
const FAMILY_ALL: &str = "pointer_index_int_form_all";
const LIMIT: usize = 6;
const SIZES: [(&str, usize); 14] = [
    ("s16", 2), ("u16", 2), ("short", 2), ("unsigned short", 2), ("s32", 4), ("u32", 4), ("int", 4), ("unsigned int", 4),
    ("f32", 4), ("float", 4), ("s64", 8), ("u64", 8), ("f64", 8), ("double", 8),
];

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `TYPE`: the spellings sorted by the length of their escaped pattern, longest first (stable).
fn type_pattern() -> String {
    let mut v: Vec<String> = SIZES.iter().map(|(t, _)| t.replace(' ', r"\s+")).collect();
    v.sort_by_key(|p| std::cmp::Reverse(p.chars().count()));
    v.join("|")
}

/// `re.sub(r'\s+', ' ', t)`.
fn squeeze(t: &[char]) -> String {
    let mut out = String::new();
    let mut gap = false;
    for &c in t {
        if py_isspace(c) {
            gap = true;
        } else {
            if gap {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        }
    }
    if gap {
        out.push(' ');
    }
    out
}

fn size_of(spelling: &str) -> usize {
    SIZES.iter().find(|(t, _)| *t == spelling).map(|x| x.1).unwrap()
}

/// `_element(clean, glob)`: the byte size and spelling of one element of the pointer or array `glob`.
fn element(clean: &[char], glob: &str, ty: &str) -> Option<(usize, String)> {
    let decl = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?({ty})[ \t]*(\*?)[ \t]*{glob}[ \t]*(\[[^\]]*\])?[ \t]*(?:=[^;]*)?;"
    ));
    for hit in decl.find_all(clean) {
        if span(&hit, 2).0 != span(&hit, 2).1 || hit[6].is_some() {
            let sp = squeeze(group(clean, &hit, 1));
            return Some((size_of(&sp), sp));
        }
    }
    let arg = re(&format!(r"[(,][ \t]*({ty})[ \t]*\*[ \t]*{glob}[ \t]*[,)]"));
    if let Some(hit) = arg.find_all(clean).first() {
        let sp = squeeze(group(clean, hit, 1));
        return Some((size_of(&sp), sp));
    }
    None
}

/// `variants(source, name)`: one child per rewritten assignment (at most 6) and one with all of them.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = &clean[part.opening..part.end.min(clean.len())];
    let ty = type_pattern();
    let index = format!(r"(?:{IDENT}|\d+)(?:\s*[-+*]\s*(?:{IDENT}|\d+))?");
    let assign = re_m(&format!(
        r"^([ \t]*)((?:{IDENT}[ \t]*\*[ \t]*)?)({IDENT})\s*=\s*(?:(?&)\s*({IDENT})\s*\[\s*({index})\s*\]|({IDENT})\s*\+\s*({index}))\s*;"
    ));
    let mut found: Vec<(usize, usize, Text)> = vec![];
    for hit in assign.find_all(body) {
        let glob: String = if hit[8].is_some() { group(body, &hit, 4) } else { group(body, &hit, 6) }.iter().collect();
        let idx_t = if hit[10].is_some() { group(body, &hit, 5) } else { group(body, &hit, 7) };
        let idx_s: String = idx_t.iter().collect::<String>();
        let idx = idx_s.trim_matches(|c: char| py_isspace(c)).to_string();
        let Some((size, spelling)) = element(clean, &glob, &ty) else { continue };
        if !idx.is_empty() && idx.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let lhs: String = group(body, &hit, 3).iter().collect();
        if re(&format!(r"\b{lhs}\b")).search(&chars(&idx), 0).is_some() || lhs == glob {
            continue;
        }
        let scaled = if idx.contains(['-', '+', '*']) { format!("({idx}) * {size}") } else { format!("{idx} * {size}") };
        let indent: String = group(body, &hit, 1).iter().collect();
        let decl: String = group(body, &hit, 2).iter().collect();
        let text = format!("{indent}{decl}{lhs} = ({spelling} *) ({scaled} + (s32) {glob});");
        let (h0, h1) = span(&hit, 0);
        found.push((part.opening + h0, part.opening + h1, chars(&text)));
    }
    found.truncate(LIMIT);
    let mut out: Vec<(String, Text)> = found.iter().map(|one| (FAMILY.to_string(), edit(source, std::slice::from_ref(one)))).collect();
    if found.len() > 1 {
        out.push((FAMILY_ALL.to_string(), edit(source, &found)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_index_int_form.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
