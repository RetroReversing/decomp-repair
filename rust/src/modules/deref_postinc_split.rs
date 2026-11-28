//! deref_postinc_split.py: a read through a post-incremented pointer, `x = *p++;`, written as `x = *p; p++;`.
//! All inputs return `Vec` cleanly without `"ni"` fallbacks.
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, Edit};
use super::wave10_p_util::{gn, gspan, line_start};
use super::{cs, rx};

type Text = Vec<char>;
const FAMILY: &str = "deref_postinc_split";
const LIMIT: usize = 8;

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|volatile)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let stmt_re = rx(
        &[&cs(&format!(
            r"(?<=[;{{}}])(?P<space>\s*)(?P<text>(?P<dest>{IDENT})\s*=\s*\*\s*(?P<var>{IDENT})\s*(?P<op>\+\+|--)\s*;)"
        ))],
        0,
    );
    let sites: Vec<_> = finditer(&stmt_re, &part.clean, part.opening, part.end)
        .into_iter()
        .filter(|hit| gn(&part.clean, hit, &stmt_re, "dest") != gn(&part.clean, hit, &stmt_re, "var"))
        .collect();
    if sites.is_empty() {
        return vec![];
    }
    let build = |chosen: &[&Vec<Option<usize>>]| -> Text {
        let mut edits: Vec<Edit> = Vec::with_capacity(chosen.len());
        for hit in chosen {
            let (ts, te) = gspan(hit, &stmt_re, "text").unwrap();
            let line = line_start(source, ts);
            let indent = &source[line..ts];
            let dest = gn(&part.clean, hit, &stmt_re, "dest");
            let var = gn(&part.clean, hit, &stmt_re, "var");
            let op = gn(&part.clean, hit, &stmt_re, "op");
            let mut repl = Vec::new();
            repl.extend_from_slice(&dest);
            repl.extend_from_slice(&cs(" = *"));
            repl.extend_from_slice(&var);
            repl.push(';');
            if strip(indent).is_empty() {
                repl.push('\n');
                repl.extend_from_slice(indent);
            } else {
                repl.push(' ');
            }
            repl.extend_from_slice(&var);
            repl.extend_from_slice(&op);
            repl.push(';');
            edits.push((ts, te, repl));
        }
        edit(source, &edits)
    };
    let mut order: Vec<Vec<&Vec<Option<usize>>>> = Vec::new();
    if sites.len() > 1 {
        order.push(sites.iter().collect());
    }
    for site in &sites {
        order.push(vec![site]);
    }
    let mut results: Vec<(String, Text)> = Vec::new();
    for chosen in order {
        let text = build(&chosen);
        if !results.iter().any(|(_, existing)| *existing == text) {
            results.push((FAMILY.to_string(), text));
        }
        if results.len() >= LIMIT {
            break;
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "deref_postinc_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&cs(f)), s(t)])
        })),
        _ => None,
    }
}
