//! local_read_fence.py: a pointer local's one read in a statement taken through a fenced scratch copy.
//! `scoped_copies` and `opened` read that shape back as the plain statement, for the modules that undo a search's fences.
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, view};
use super::local_weight_ladder::{declaration, units_counted};
use super::pattern_repairs::{finditer, group, re, slice};
use super::{cs, escape};
use std::collections::{BTreeMap, HashSet};

const FAMILY: &str = "local_read_fence";
const LIMIT: usize = 60;
const DEPTHS: [usize; 2] = [1, 2];

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn pointers(source: &[char], name: &[char]) -> BTreeMap<Text, Text> {
    let mut found = BTreeMap::new();
    let Some(part) = view(source, name) else { return found };
    for text in slice(&part.clean, part.opening + 1, part.end).split(|&c| c == '\n') {
        if let Some(m) = declaration(text) {
            let init: &[char] = if m[10].is_some() { group(text, &m, 5) } else { &[] };
            let gap = group(text, &m, 3);
            if gap.contains(&'*') && init.is_empty() {
                let stars = gap.iter().filter(|&&c| c == '*').count();
                found.insert(group(text, &m, 4).to_vec(), cs(&format!("{} {}", st(group(text, &m, 2)), "*".repeat(stars))));
            }
        }
    }
    found
}

fn fenced(text: &[char], local: &[char], declared: &[char], depth: usize) -> Option<Text> {
    let scratch = format!("__fence_{}", st(local));
    let clean = blank(text);
    let name = esc(local);
    let wrapped = format!(r"(?:\(\s*)*{name}\b(?:\s*\))*");
    let bad = format!(
        r"(?&)\s*(?:\(\s*)*{name}\b|(?:\+\+|--)\s*{wrapped}|(?<![\w.>]){wrapped}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))"
    );
    if re(&bad).search(&clean, 0).is_some() {
        return None;
    }
    let read = re(&format!(r"(?<![\w.>]){name}\b(?!\s*(?:[-+*/%&|^]|<<|>>)?=(?!=))"));
    if read.find_all(text).len() != 1 {
        return None;
    }
    let stripped = strip(text);
    let m = read.search(stripped, 0)?;
    let mut body: Text = stripped[..m[0].unwrap()].to_vec();
    body.extend(cs(&scratch));
    body.extend_from_slice(&stripped[m[1].unwrap()..]);
    let fence = format!("{}{scratch} = {};{}", "do { ".repeat(depth), st(local), " } while (0);".repeat(depth));
    Some(cs(&format!("{{ {}{scratch}; {fence} {} }}", st(declared), st(&body))))
}

/// `variants(source, name)`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let ptrs = pointers(source, name);
    if ptrs.is_empty() {
        return vec![];
    }
    let (found, _) = units_counted(source, name);
    let Some(part) = view(source, name) else { return vec![] };
    let mut result: Vec<(String, Text)> = vec![];
    let mut seen: HashSet<Text> = HashSet::new();
    let mut add = |text: Text, result: &mut Vec<(String, Text)>| {
        if text != source && seen.insert(text.clone()) {
            result.push((FAMILY.into(), text));
        }
    };
    let cleaned = blank(source);
    for (local, declared) in &ptrs {
        let l = esc(local);
        if re(&format!(r"\b__fence_{l}\b")).search(&cleaned, 0).is_some() {
            continue;
        }
        if re(&format!(r"(?&)\s*(?:\(\s*)*{l}\b")).search(part.body(), 0).is_some() {
            continue;
        }
        let reads: Vec<_> = found.iter().filter(|u| u.3.get(local) == Some(&1)).collect();
        for depth in DEPTHS {
            let mut edits = vec![];
            for (start, end, text, _) in &reads {
                let Some(f) = fenced(text, local, declared, depth) else { continue };
                edits.push((*start, *end, f.clone()));
                add(edit(source, &[(*start, *end, f)]), &mut result);
            }
            if edits.len() > 1 {
                add(edit(source, &edits), &mut result);
            }
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

/// The scoped scratch copies this family writes, `{ T *__fence_p; do { __fence_p = p; } while (0); __fence_p->n -= k; }` (or the
/// same with its loop already opened to a block): the block's span and the statement as it read before, `p->n -= k;`.
/// Only the family's own name for the copy is read (`__fence_` and the local's), so the copy has the local's type; a copy
/// that is written, stepped or has its address taken, and a body that is not one simple statement, are left alone.
pub fn scoped_copies(clean: &[char], source: &[char], start: usize, end: usize) -> Vec<(usize, usize, Text)> {
    let head = re(r"\{\s*(?:(?:const|volatile|unsigned|signed|struct|union)\s+)*[A-Za-z_]\w*[\s*]*\*\s*__fence_(\w+)\s*;\s*");
    let open = re(r"(?:do\s*)?\{\s*");
    let shut = re(r"\}\s*(?:while\s*\(\s*0\s*\)\s*;\s*)?");
    let control = re(r"(?:if|for|while|do|else|switch|return|goto|case|default|break|continue)\b");
    let mut found = vec![];
    for m in finditer(&head, clean, start, end) {
        let local = group(clean, &m, 1).to_vec();
        let copy = format!("__fence_{}", esc(&local));
        let mut at = m[1].unwrap();
        let mut depth = 0;
        while let Some(o) = open.match_at(clean, at) {
            at = o[1].unwrap();
            depth += 1;
        }
        let Some(set) = re(&format!(r"{copy}\s*=\s*{}\s*;\s*", esc(&local))).match_at(clean, at) else { continue };
        at = set[1].unwrap();
        let closed = (0..depth).all(|_| match shut.match_at(clean, at) {
            Some(c) => {
                at = c[1].unwrap();
                true
            }
            None => false,
        });
        if !closed {
            continue;
        }
        let Some(stop) = (at..end.min(clean.len())).find(|&i| ";{}".contains(clean[i])).filter(|&i| clean[i] == ';') else { continue };
        let Some(tail) = re(r"\s*\}").match_at(clean, stop + 1) else { continue };
        let body = slice(clean, at, stop);
        let written = format!(r"(?:&|\+\+|--)\s*(?:\(\s*)*{copy}\b(?!\s*(?:->|\[))|\b{copy}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))");
        let read = re(&format!(r"\b{copy}\b"));
        let hits = read.find_all(body);
        if control.match_at(body, 0).is_some() || hits.is_empty() || re(&written).search(body, 0).is_some() {
            continue;
        }
        let kept = slice(source, at, stop + 1);
        let mut text: Text = vec![];
        let mut last = 0;
        for h in finditer(&read, body, 0, body.len()) {
            text.extend_from_slice(&kept[last..h[0].unwrap()]);
            text.extend_from_slice(&local);
            last = h[1].unwrap();
        }
        text.extend_from_slice(&kept[last..]);
        found.push((m[0].unwrap(), tail[1].unwrap(), text));
    }
    found
}

/// `source` with every scoped scratch copy in `name` written as its plain statement, or `None` when it has none.
pub fn opened(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let edits = scoped_copies(&part.clean, source, part.opening + 1, part.end);
    if edits.is_empty() { None } else { Some(edit(source, &edits)) }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_read_fence.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        n if n.starts_with("local_read_fence.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(body: &str) -> Option<String> {
        let source = format!("s32 f(Rec *p, s32 k) {{\n    p->a += k;\n    {body}\n    return 0;\n}}\n");
        opened(&cs(&source), &cs("f")).map(|x| st(&x).lines().nth(2).unwrap().trim().to_string())
    }

    #[test]
    fn a_scoped_copy_reads_back_as_the_statement_it_was_made_from() {
        assert_eq!(plain("{ Rec *__fence_p; do { __fence_p = p; } while (0); __fence_p->n -= k; }").as_deref(), Some("p->n -= k;"));
        assert_eq!(plain("{ Rec *__fence_p; do { do { __fence_p = p; } while (0); } while (0); q = __fence_p->n; }").as_deref(), Some("q = p->n;"));
        // the loop already opened to a block (scaffold_strip.unfence)
        assert_eq!(plain("{ Rec *__fence_p; { __fence_p = p; } __fence_p->n -= k; }").as_deref(), Some("p->n -= k;"));
        assert_eq!(plain("{ Rec *__fence_p; do { __fence_p = p; } while (0); ++__fence_p->n; }").as_deref(), Some("++p->n;"));
    }

    #[test]
    fn what_the_family_writes_comes_back() {
        let source = cs("s32 f(s32 k) {\n    Rec *p;\n    p = g();\n    p->n -= k;\n    return 0;\n}\n");
        let made = variants(&source, &cs("f"));
        assert!(!made.is_empty());
        assert!(made.iter().all(|(_, x)| opened(x, &cs("f")).as_deref() == Some(&source[..])));
    }

    #[test]
    fn copies_it_cannot_prove_are_left_alone() {
        for body in [
            "{ Rec *__fence_p; do { __fence_p = q; } while (0); __fence_p->n -= k; }", // another pointer's value
            "{ Rec *__fence_p; do { __fence_p = p; } while (0); __fence_p++; }",
            "{ Rec *__fence_p; do { __fence_p = p; } while (0); g(&__fence_p); }",
            "{ Rec *__fence_p; do { __fence_p = p; } while (0); __fence_p->n -= k; h(); }", // two statements
            "{ Rec *__fence_p; do { __fence_p = p; } while (0); if (__fence_p->n) h(); }",
            "{ Rec *t; do { t = p; } while (0); t->n -= k; }", // not this family's name: its type may differ
        ] {
            assert_eq!(plain(body), None, "{body}");
        }
    }
}
