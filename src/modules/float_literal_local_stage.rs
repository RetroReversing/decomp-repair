//! float_literal_local_stage.py: hold a float multiplier in the result local before a multiply/divide expression.
//! Texts are `&[char]`, every index a code-point offset.
use super::csource::find;
use super::float_local_safety::unshadowed;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::{cs, escape};

const FAMILY: &str = "float_literal_local_stage";

type Text = Vec<char>;

fn esc(t: &[char]) -> String { escape(t).iter().collect() }
fn st(t: &[char]) -> String { t.iter().collect() }

/// `variants(source, name, header='')`; `None` only when `unshadowed` hands a slice to the Python.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let (part, span_) = (view(source, name), find(source, name));
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let (Some(part), Some(span_)) = (part, span_) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(slice(&part.clean, span_.0, part.end), 0).is_some() { return Some(vec![]); }
    if re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bf32\s*;|(?m:^\s*#\s*(?:define|undef)\s+f32\b)").search(&macros, 0).is_some() { return Some(vec![]); }
    let pair = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*\(\s*({IDENT})\s*\*\s*([-+]?\d+\.\d*[fF])\s*\)\s*/\s*([-+]?\d+\.\d*[fF])\s*;"));
    let mut groups: Vec<Edit> = vec![];
    let mut by_shape: Vec<((Text, Text, Text, Text), Vec<Edit>)> = vec![];
    let clean = &part.clean;
    for hit in finditer(&pair, clean, part.opening + 1, part.end) {
        let (pad, dst, src) = (group(clean, &hit, 1), group(clean, &hit, 2), group(clean, &hit, 3));
        let (factor, div) = (group(clean, &hit, 4), group(clean, &hit, 5));
        if !unshadowed(clean, part.opening as isize, part.end as isize, &[dst.to_vec(), src.to_vec()])? { continue; }
        let bad = dst == src
            || re_m(&format!(r"^\s*f32\s+{}\s*;", esc(dst))).find_all(slice(clean, part.opening, part.end)).len() != 1
            || re(&format!(r"\bf32\s+{}\b", esc(src))).find_all(slice(clean, span_.0, part.end)).len() != 1
            || [dst, src].iter().any(|n| {
                re(&format!(r"(?&)\s*\(*\s*{}\b", esc(n))).search(slice(clean, span_.0, part.end), 0).is_some()
                    || re_m(&format!(r"^\s*#\s*(?:define|undef)\s+[^\n]*\b{}\b", esc(n))).search(&macros, 0).is_some()
            });
        if bad { continue; }
        let replacement = cs(&format!("{p}{d} = {f};\n{p}{d} = ({s} * {d}) / {v};", p = st(pad), d = st(dst), f = st(factor), s = st(src), v = st(div)));
        let change = (span(&hit, 0).0, span(&hit, 0).1, replacement);
        groups.push(change.clone());
        let key = (dst.to_vec(), src.to_vec(), factor.to_vec(), div.to_vec());
        match by_shape.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push(change),
            None => by_shape.push((key, vec![change])),
        }
        if groups.len() == 8 { break; }
    }
    let mut out: Vec<(String, Text)> = groups.iter().map(|c| (FAMILY.to_string(), edit(source, std::slice::from_ref(c)))).collect();
    for (_, same) in &by_shape {
        if same.len() > 1 { out.push((FAMILY.to_string(), edit(source, same))); }
    }
    if groups.len() > 1 && by_shape.len() > 1 { out.push((FAMILY.to_string(), edit(source, &groups))); }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_literal_local_stage.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
