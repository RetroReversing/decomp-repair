//! staged_float_negation.py: stage a conditional float negation through a fresh float local.
//! `None` (keep the Python): `float_local_safety::unshadowed` handed over.
use super::csource::find;
use super::float_local_safety::unshadowed;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::wave3_m_util::grp;
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "staged_float_negation";

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    for p in [r"\bc\.lt\.s\b", r"\bbc1t\b", r"\bneg\.s\b", r"\bmov\.s\b"] {
        if re(p).search(asm, 0).is_none() {
            return Some(vec![]);
        }
    }
    let (part, span) = (view(source, name), find(source, name));
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let (Some(part), Some(span)) = (part, span) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean[span.0.min(part.end)..part.end], 0).is_some() {
        return Some(vec![]);
    }
    if re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bf32\s*;|(?m:^\s*#\s*(?:define|undef)\s+f32\b)").search(&macros, 0).is_some() {
        return Some(vec![]);
    }
    let explicit_else = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*-\s*({IDENT})\s*;[ \t]*\n[ \t]*if\s*\(\s*\3\s*>\s*0\.0[fF]\s*\)\s*\{{\s*\2\s*=\s*\3\s*;\s*\}}"
    ));
    let else_re = re(r"\s*else\b");
    let mut out = vec![];
    for hit in finditer(&explicit_else, &part.clean, part.opening + 1, part.end) {
        let pad = grp(&part.clean, &hit, 1).unwrap().to_vec();
        let dst = grp(&part.clean, &hit, 2).unwrap().to_vec();
        let src = grp(&part.clean, &hit, 3).unwrap().to_vec();
        if !unshadowed(&part.clean, part.opening as isize, part.end as isize, &[dst.clone(), src.clone()])? {
            continue;
        }
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if dst == src
            || else_re.match_at(slice(&part.clean, he, part.end), 0).is_some()
            || re(r"/[*/]|#").search(&source[hs..he], 0).is_some()
        {
            continue;
        }
        let region = &part.clean[part.opening..part.end];
        let bad = [&dst, &src].iter().any(|n| {
            let e: String = escape(n).iter().collect();
            re(&format!(r"\bf32\s+{e}\s*;")).find_all(region).len() != 1
                || re_m(&format!(r"^\s*#\s*(?:define|undef)\s+{e}\b")).search(&macros, 0).is_some()
        });
        if bad {
            continue;
        }
        let mut local = "repair_float_select".to_string();
        while re(&format!(r"\b{local}\b")).search(&macros, 0).is_some() {
            local.push('_');
        }
        let (p, s, d) = (pad.iter().collect::<String>(), src.iter().collect::<String>(), dst.iter().collect::<String>());
        let text = cs(&format!("{p}if ({s} > 0.0f) {{ {local} = {s}; }} else {{ {local} = -{s}; }}\n{p}{d} = {local};"));
        let edits = vec![(part.opening + 1, part.opening + 1, cs(&format!("\n    f32 {local};"))), (hs, he, text)];
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out.truncate(8);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "staged_float_negation.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
