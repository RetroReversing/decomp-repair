//! staged_narrow_store_repairs.py: a narrowing cast on a store, done through a narrow local first. Complete for every argument.
use super::csource::strip;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re_m, span, Edit};
use super::cs;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "staged_narrow_store";
const LIMIT: usize = 8;
const NARROW: &str = r"(?:s16|u16|s8|u8|short|signed\s+short|unsigned\s+short|char|signed\s+char|unsigned\s+char)";

fn runs(clean: &[char], base: usize, end: usize) -> Vec<Vec<Caps>> {
    let store = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<lhs>[^;{{}}=\n]*(?:\.|->|\*|\[)[^;{{}}=\n]*?)[ \t]*=(?!=)[ \t]*\(\s*(?P<type>{NARROW})\s*\)\s*(?P<expr>[^;{{}}\n]+);[ \t]*$"
    ));
    let (mut out, mut current): (Vec<Vec<Caps>>, Vec<Caps>) = (vec![], vec![]);
    let mut last: Option<usize> = None;
    for hit in finditer(&store, clean, base, end) {
        let (s, e) = span(&hit, 0);
        if last.is_some_and(|l| strip(&clean[l..s.max(l)]).is_empty() && l <= s) {
            current.push(hit);
        } else {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            current = vec![hit];
        }
        last = Some(e);
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

fn staged(clean: &[char], hits: &[Caps]) -> (Vec<Edit>, Vec<(String, Text)>) {
    let mut edits = vec![];
    let mut declared = vec![];
    for (i, hit) in hits.iter().enumerate() {
        let local = format!("__repair_narrow_{i}");
        let g = |k: usize| -> String { group(clean, hit, k).iter().collect() };
        let (indent, lhs, ty, expr) = (g(1), g(2), g(3), g(4));
        let (s, e) = span(hit, 0);
        edits.push((s, e, cs(&format!("{indent}{local} = ({ty}) {expr};\n{indent}{} = {local};", strip(&cs(&lhs)).iter().collect::<String>()))));
        declared.push((local, cs(&ty)));
    }
    (edits, declared)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if cs("__repair_narrow_").len() <= source.len() && source.windows(16).any(|w| w == cs("__repair_narrow_").as_slice()) {
        return vec![];
    }
    let (base, end) = (part.opening + 1, part.end);
    let all = runs(&part.clean, base, end);
    if all.is_empty() {
        return vec![];
    }
    let newline = source.iter().skip(part.opening).position(|&c| c == '\n').map(|p| p + part.opening);
    let tidy = newline.is_some_and(|n| strip(&source[part.opening + 1..n.max(part.opening + 1)]).is_empty());
    let (opening, separator) = if tidy { (newline.unwrap() + 1, true) } else { (part.opening + 1, false) };
    let mut result: Vec<(String, Text)> = vec![];
    for hits in &all {
        let mut choices: Vec<&[Caps]> = vec![hits];
        if hits.len() > 1 {
            choices.push(&hits[..1]);
            choices.push(&hits[hits.len() - 1..]);
        }
        for chosen in choices {
            let (mut edits, declared) = staged(&part.clean, chosen);
            let decls: String = declared
                .iter()
                .map(|(local, kind)| {
                    let k: String = kind.iter().collect();
                    if separator { format!("    {k} {local};\n") } else { format!(" {k} {local};") }
                })
                .collect();
            edits.push((opening, opening, cs(&decls)));
            let text = edit(source, &edits);
            if !result.iter().any(|(_, t)| *t == text) {
                result.push((FAMILY.to_string(), text));
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "staged_narrow_store_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
