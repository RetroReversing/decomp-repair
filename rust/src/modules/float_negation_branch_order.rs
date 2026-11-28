//! float_negation_branch_order.py: the opposite initialization order for a conditional float negation.
//!
//! `None` (keep the Python): `float_local_safety::unshadowed` hands over.
use super::csource::find;
use super::float_local_safety::unshadowed;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::escape;

type Text = Vec<char>;
const FAMILY: &str = "float_negation_branch_order";
const LIMIT: usize = 8;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn join(parts: &[&[char]]) -> Text {
    parts.concat()
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if !["\\bc\\.lt\\.s\\b", "\\bbc1t\\b", "\\bneg\\.s\\b"].iter().all(|p| re(p).search(asm, 0).is_some()) {
        return none;
    }
    let (part, sp) = (view(source, name), find(source, name));
    let (Some(part), Some(sp)) = (part, sp) else { return none };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(slice(&part.clean, sp.0, part.end), 0).is_some() {
        return none;
    }
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    if re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bf32\s*;").search(&macros, 0).is_some()
        || re_m(r"^\s*#\s*(?:define|undef)\s+f32\b").search(&macros, 0).is_some()
    {
        return none;
    }
    let plain = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*({IDENT})\s*;[ \t]*\n[ \t]*if\s*\(\s*!\s*\(\s*\3\s*>\s*0\.0[fF]\s*\)\s*\)\s*\{{\s*\2\s*=\s*-\s*\3\s*;\s*\}}"
    ));
    let explicit_else = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*-\s*({IDENT})\s*;[ \t]*\n[ \t]*if\s*\(\s*\3\s*>\s*0\.0[fF]\s*\)\s*\{{\s*\2\s*=\s*\3\s*;\s*\}}"
    ));
    let clean = &part.clean;
    let mut hits: Vec<(Vec<Option<usize>>, bool)> = finditer(&plain, clean, part.opening + 1, part.end).into_iter().map(|h| (h, false)).collect();
    hits.extend(finditer(&explicit_else, clean, part.opening + 1, part.end).into_iter().map(|h| (h, true)));
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let else_re = re(r"\s*else\b");
    for (hit, explicit) in &hits {
        let (dst, src) = (group(clean, hit, 2), group(clean, hit, 3));
        if !unshadowed(clean, part.opening as isize, part.end as isize, &[dst.to_vec(), src.to_vec()])? {
            continue;
        }
        let (h0, h1) = span(hit, 0);
        if dst == src || else_re.match_at(slice(clean, h1, part.end), 0).is_some() {
            continue;
        }
        if re(r"/[*/]|#").search(&source[h0..h1], 0).is_some() {
            continue;
        }
        let bad = [dst, src].iter().any(|var| {
            let v = esc(var);
            count_f32(&v, slice(clean, part.opening, part.end)) != 1
                || re_m(&format!(r"^\s*#\s*(?:define|undef)\s+{v}\b")).search(&macros, 0).is_some()
        });
        if bad {
            continue;
        }
        let indent = group(clean, hit, 1);
        let replacement = if *explicit {
            join(&[
                indent, &chars("if ("), src, &chars(" > 0.0f) {\n"), indent, &chars("    "), dst, &chars(" = "), src, &chars(";\n"),
                indent, &chars("} else {\n"), indent, &chars("    "), dst, &chars(" = -"), src, &chars(";\n"), indent, &chars("}"),
            ])
        } else {
            join(&[
                indent, dst, &chars(" = -"), src, &chars(";\n"), indent, &chars("if ("), src, &chars(" > 0.0f) {\n"), indent,
                &chars("    "), dst, &chars(" = "), src, &chars(";\n"), indent, &chars("}"),
            ])
        };
        edits.push((h0, h1, replacement));
        if edits.len() >= LIMIT {
            break;
        }
    }
    let mut out: Vec<(String, Text)> = edits.iter().map(|e| (FAMILY.to_string(), edit(source, std::slice::from_ref(e)))).collect();
    if edits.len() > 1 {
        out.push((FAMILY.to_string(), edit(source, &edits)));
    }
    Some(out)
}

fn count_f32(var: &str, t: &[char]) -> usize {
    finditer(&re(&format!(r"\bf32\s+{var}\s*;")), t, 0, t.len()).len()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_negation_branch_order.variants" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &header) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
