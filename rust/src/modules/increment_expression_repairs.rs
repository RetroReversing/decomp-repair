//! increment_expression_repairs.py: keep narrow increment rounding inside expressions, as observed with older GCC.
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, escape};

type Text = Vec<char>;

/// `FAMILIES`.
pub const FAMILIES: [&str; 2] = ["prefix_increment_result", "postincrement_store"];

/// `variants(source, name)`: `(family, new_source)` pairs, at most 8 before the order-preserving dedupe.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let decls = locals_for(&part);
    let names: Vec<Text> = decls.iter().map(|d| d.name(&part).to_vec()).collect();
    let ident = re(IDENT);
    let mut out: Vec<(String, Text)> = vec![];
    for decl in &decls {
        let variable = decl.name(&part);
        let v: String = escape(variable).iter().collect();
        let increment = format!(r"{v}\s*(?:\+=\s*1|=\s*{v}\s*\+\s*1)\s*;");
        let boundary = r"(?<=[;{}])\s*";
        let prefix = format!(r"{boundary}{increment}\s*({IDENT})\s*=\s*{v}\s*;");
        let postfix = format!(r"{boundary}({IDENT}(?:\s*->\s*{IDENT})?)\s*=\s*{v}\s*;\s*{increment}");
        for (family, pattern) in FAMILIES.iter().zip([prefix, postfix]) {
            for hit in finditer(&re(&pattern), &part.clean, part.opening, part.end - 1) {
                let dest = group(&part.clean, &hit, 1);
                if ident.find_all(dest).iter().any(|m| group(dest, m, 0) == variable) {
                    continue;
                }
                if !dest.windows(2).any(|w| w == ['-', '>']) && !names.iter().any(|n| n == dest) {
                    continue;
                }
                let d: String = dest.iter().collect();
                let v_: String = variable.iter().collect();
                let expr = if *family == FAMILIES[0] { format!("++{v_}") } else { format!("{v_}++") };
                let (a, b) = span(&hit, 0);
                out.push((family.to_string(), edit(source, &[(a, b, cs(&format!("\n{d} = {expr};")))])));
                if out.len() >= 8 {
                    return out;
                }
            }
        }
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for x in out {
        if !seen.contains(&x) {
            seen.push(x);
        }
    }
    seen
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "increment_expression_repairs.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
