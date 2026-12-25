//! repeated_block_order_swap.py: the same two neighbouring assignments swapped in every block that repeats them.
use super::cs;
use super::csource::{blank, find, unbraced_body};
use super::integer_repair_support::View;
use super::line_scan::{lines, mentions, Line};
use super::pattern_repairs::{group, re, slice, slice_from};
use super::escape;

const FAMILY: &str = "repeated_block_order_swap";
const ONE_FAMILY: &str = "repeated_block_order_swap_one";
const MAX_KEYS: usize = 6;
const MAX_ONE: usize = 6;

type Occurrence = (Vec<char>, Vec<char>, Line, Line);

/// `_pairs(source, name)`: neighbouring one-line assignments to two different variables that do not mention each other.
fn pairs(source: &[char], name: &[char]) -> Vec<Occurrence> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let head = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*{{", escape(name).iter().collect::<String>())).search(slice(&clean, span.0, span.1), 0);
    let Some(head) = head else { return vec![] };
    let part = View { source: source.to_vec(), clean, opening: span.0 + head[1].unwrap() - 1, end: span.1 };
    let body = lines(&part, source);
    let assign = re(r"^([ \t]*)([A-Za-z_]\w*)\s*=(?!=)\s*([^;{}]*);[ \t]*$");
    let busy = re(r"[A-Za-z_]\w*\s*\(|\+\+|--");
    let mut found = vec![];
    for i in 0..body.len().saturating_sub(1) {
        let (a, b) = (&body[i], &body[i + 1]);
        let (Some(first), Some(second)) = (assign.match_at(&a.text, 0), assign.match_at(&b.text, 0)) else { continue };
        let (n1, v1) = (group(&a.text, &first, 2), group(&a.text, &first, 3));
        let (n2, v2) = (group(&b.text, &second, 2), group(&b.text, &second, 3));
        if unbraced_body(&part.clean, a.start) || n1 == n2 || mentions(v2, n1) || mentions(v1, n2) {
            continue;
        }
        if busy.search(v1, 0).is_some() || busy.search(v2, 0).is_some() {
            continue;
        }
        found.push((n1.to_vec(), n2.to_vec(), a.clone(), b.clone()));
    }
    found
}

fn swap(source: &[char], occurrences: &[&Occurrence]) -> Vec<char> {
    let mut sorted: Vec<&&Occurrence> = occurrences.iter().collect();
    sorted.sort_by_key(|o| o.2.start);
    let mut source = source.to_vec();
    for o in sorted.into_iter().rev() {
        let (first, second) = (&o.2, &o.3);
        let mut next = source[..first.start.min(source.len())].to_vec();
        next.extend_from_slice(&second.source);
        next.push('\n');
        next.extend_from_slice(&first.source);
        next.push('\n');
        next.extend_from_slice(slice_from(&source, second.end));
        source = next;
    }
    source
}

/// `variants(source, name)`: every occurrence of a repeated pair swapped at once, and each single occurrence swapped.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let found = pairs(source, name);
    if found.is_empty() {
        return vec![];
    }
    let mut keys: Vec<((Vec<char>, Vec<char>), Vec<&Occurrence>)> = vec![];
    for o in &found {
        let key = (o.0.clone(), o.1.clone());
        match keys.iter_mut().find(|k| k.0 == key) {
            Some(k) => k.1.push(o),
            None => keys.push((key, vec![o])),
        }
    }
    keys.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    let mut out = vec![];
    for (_, occ) in keys.iter().take(MAX_KEYS) {
        if occ.len() > 1 {
            let text = swap(source, occ);
            if text != source {
                out.push((cs(FAMILY), text));
            }
        }
    }
    for o in found.iter().take(MAX_ONE) {
        let text = swap(source, &[o]);
        if text != source {
            out.push((cs(ONE_FAMILY), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_block_order_swap.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn an_unbraced_body_keeps_its_own_statement() {
        let src = "void f(s32 p) {\n    s32 a;\n    s32 b;\n    if (p)\n        a = 5;\n    b = 5;\n    g(a, b);\n}\n";
        assert!(run_all(src).is_empty());
        assert_eq!(run_all(&src.replace("    if (p)\n", "")).len(), 1);
    }
}
