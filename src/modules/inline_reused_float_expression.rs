//! inline_reused_float_expression.py: inline a float temporary reused only by adjacent assignment/use pairs.
use super::csource::{find, sub_with};
use super::float_local_safety::unshadowed;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "inline_reused_float_expression";

fn word(name: &[char]) -> String {
    format!(r"\b{}\b", escape(name).iter().collect::<String>())
}

fn defined(macros: &[char], name: &str) -> bool {
    re_m(&format!(r"^\s*#\s*(?:define|undef)\s+{name}\b")).search(macros, 0).is_some()
}

/// `variants(source, name, header='')`: children inlining a float local into its field store. `None`: the Python
/// reads `unshadowed`'s slice from the end (never for a located function; kept for safety).
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let part = view(source, name);
    let span_ = find(source, name);
    let (Some(part), Some(sp)) = (part, span_) else { return Some(vec![]) };
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let macro_re = re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*");
    if macro_re.search(&macros, 0).is_none() || re(r"\b(?:volatile|asm|__asm__)\b").search(slice(&part.clean, sp.0, part.end), 0).is_some() {
        return Some(vec![]);
    }
    if re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bf32\s*;|(?m:^\s*#\s*(?:define|undef)\s+f32\b)").search(&macros, 0).is_some() {
        return Some(vec![]);
    }
    let pair = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*([^;{{}}\n]+);[ \t]*\n[ \t]*(M2C_FIELD\([^;{{}}\n]+;)"
    ));
    let assign = r"(?<![<>=!])=(?!=)";
    let mut groups: Vec<(Text, Vec<Vec<Option<usize>>>)> = vec![];
    for hit in finditer(&pair, &part.clean, part.opening + 1, part.end) {
        let (local, expr, consumer) = (group(&part.clean, &hit, 1), group(&part.clean, &hit, 2), group(&part.clean, &hit, 3));
        let w = word(local);
        if re(&w).find_all(consumer).len() != 1 || re(&w).search(expr, 0).is_some() {
            continue;
        }
        if re(&format!(r"\+\+|--|{assign}")).search(expr, 0).is_some()
            || re(r"\+\+|--").search(consumer, 0).is_some()
            || re(assign).find_all(consumer).len() != 1
        {
            continue;
        }
        let both: Text = [expr, &[' '][..], consumer].concat();
        if re(&format!(r"\b({IDENT})\s*\(")).find_all(&both).iter().any(|m| group(&both, m, 1) != cs("M2C_FIELD").as_slice()) {
            continue;
        }
        let names: BTreeSet<Text> = re(&format!(r"\b{IDENT}\b")).find_all(&both).iter().map(|m| both[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        if names.iter().any(|n| *n != cs("M2C_FIELD") && defined(&macros, &escape(n).iter().collect::<String>())) {
            continue;
        }
        if re(r"M2C_FIELD\(.*\)\s*=(?!=)").match_at(consumer, 0).is_none() {
            continue;
        }
        let whole = slice(source, hit[0].unwrap(), hit[1].unwrap());
        if re(r"/[*/]|#").search(whole, 0).is_some() {
            continue;
        }
        match groups.iter_mut().find(|g| g.0 == local) {
            Some(g) => g.1.push(hit),
            None => groups.push((local.to_vec(), vec![hit])),
        }
    }
    let mut out = vec![];
    for (local, hits) in &groups {
        if !unshadowed(&part.clean, part.opening as isize, part.end as isize, &[local.clone()])? {
            continue;
        }
        let inner = slice(&part.clean, part.opening, part.end);
        let e: String = escape(local).iter().collect();
        if re_m(&format!(r"^\s*f32\s+{e}\s*;")).find_all(inner).len() != 1 {
            continue;
        }
        if re(&word(local)).find_all(inner).len() != 1 + 2 * hits.len() {
            continue;
        }
        if defined(&macros, &e) {
            continue;
        }
        for hit in hits {
            let consumer = span(hit, 3);
            let consumer = slice(source, consumer.0, consumer.1);
            let ex = span(hit, 2);
            let expr = slice(source, ex.0, ex.1);
            let replaced = sub_with(&re(&word(local)), consumer, |_, _| {
                let mut v = cs("((f32) (");
                v.extend_from_slice(expr);
                v.extend(cs("))"));
                v
            });
            let whole = slice(source, hit[0].unwrap(), hit[1].unwrap());
            let pad_end = whole.iter().position(|&c| c != ' ' && c != '\t').unwrap_or(whole.len());
            let mut repl = whole[..pad_end].to_vec();
            repl.extend(replaced);
            out.push((FAMILY.to_string(), edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), repl)])));
            if out.len() >= 8 {
                return Some(out);
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inline_reused_float_expression.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}
