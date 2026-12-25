//! loop_invariant_key_copy.py: a loop's invariant comparand copied into a local of its own at the loop, and the rest of the
//! arm reading the copy. Complete for every argument (no keep-Python domain); the native `enclosing_open` kernel answers as
//! the pure-Python walk ported here.
//!
//! The copy goes above the statement before the loop only when that statement does not set the variable (`v = g(); for ..`
//! copied `v` before the call), and a loop that is an unbraced body is left alone: the copy would take its place under the `if`.
use super::csource::unbraced_body;
use super::integer_repair_support::{edit, locals_for, view, written_in, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice};
use super::wave3_m_util::sub;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "loop_invariant_key_copy";
const LOOP_ONLY: &str = "loop_invariant_key_copy_loop";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

pub(crate) fn write_pattern(v: &str) -> String {
    format!(r"(?<![\w.>]){v}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?<![\w.>]){v}\s*(?:\+\+|--)|(?:\+\+|--)\s*{v}\b|(?&)\s*{v}\b")
}

fn find_from(t: &[char], ch: char, from: usize) -> Option<usize> {
    (from..t.len()).find(|&i| t[i] == ch)
}

fn rfind_before(t: &[char], ch: char, end: usize) -> isize {
    (0..end.min(t.len())).rev().find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

/// `_loop_end(clean, at, limit)`.
pub(crate) fn loop_end(clean: &[char], at: usize, limit: usize) -> Option<usize> {
    if clean[at..].starts_with(&['d', 'o']) {
        let body = find_from(clean, '{', at)?;
        let end = close(clean, body, '{', '}');
        let tail = re(r"\s*while\s*\(").match_at(clean, end.unwrap_or(0));
        let (end, tail) = (end?, tail?);
        let _ = end;
        let stop = close_paren(clean, tail[1].unwrap() - 1)?;
        let semi = find_from(clean, ';', stop)?;
        return if semi < limit { Some(semi + 1) } else { None };
    }
    let header = find_from(clean, '(', at)?;
    let after = close_paren(clean, header)?;
    let rest = re(r"\s*").match_at(clean, after).unwrap()[1].unwrap();
    if rest < clean.len() && clean[rest] == '{' {
        return close(clean, rest, '{', '}');
    }
    let semi = find_from(clean, ';', rest)?;
    if semi < limit { Some(semi + 1) } else { None }
}

/// `_block_end(clean, at, opening)`: the `}` that closes the block holding `at`.
pub(crate) fn block_end(clean: &[char], at: usize, opening: usize) -> Option<usize> {
    let (mut depth, mut index) = (0i64, at);
    while index > opening {
        index -= 1;
        if clean[index] == '}' {
            depth += 1;
        } else if clean[index] == '{' {
            if depth == 0 {
                let end = close(clean, index, '{', '}')?;
                return Some(end - 1);
            }
            depth -= 1;
        }
    }
    None
}

/// `_statement_start(clean, at, floor)`.
fn statement_start(clean: &[char], at: usize, floor: usize) -> Option<usize> {
    let mut end = at;
    while end > floor && py_isspace(clean[end - 1]) {
        end -= 1;
    }
    if end <= floor || clean[end - 1] != ';' {
        return None;
    }
    let mut index = end - 1;
    while index > floor && !";{}".contains(clean[index - 1]) {
        index -= 1;
    }
    while index < end && py_isspace(clean[index]) {
        index += 1;
    }
    if re(&format!(r"{IDENT}\s*=[^=]")).match_at(slice(clean, index, end), 0).is_some() {
        Some(index)
    } else {
        None
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|goto|setjmp|longjmp|volatile)\b").search(part.body(), 0).is_some() || re_m(r"^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let decls = locals_for(&part);
    if decls.is_empty() {
        return vec![];
    }
    let key: Text = {
        let mut found = None;
        for n in ["key", "key_copy", "key_loop"] {
            if re(&format!(r"\b{n}\b")).search(clean, 0).is_none() {
                found = Some(cs(n));
                break;
            }
        }
        match found {
            Some(k) => k,
            None => return vec![],
        }
    };
    let k = st(&key);
    let loop_re = re(r"\b(?:for|while)\s*\(|\bdo\b(?=\s*[{\w])");
    let mut out: Vec<(String, Text)> = vec![];
    for lp in finditer(&loop_re, clean, part.opening + 1, part.end) {
        let ls = lp[0].unwrap();
        if unbraced_body(clean, ls) {
            continue;
        }
        let Some(end) = loop_end(clean, ls, part.end) else { continue };
        let Some(block) = block_end(clean, ls, part.opening) else { continue };
        if end > block {
            continue;
        }
        let text = slice(clean, ls, end);
        for decl in &decls {
            let var = decl.name(&part).to_vec();
            let v = esc(&var);
            let reads = re(&format!(r"(?<![\w.>]){v}\b")).find_all(text).len();
            if reads == 0 || re(&write_pattern(&v)).search(text, 0).is_some() || decl.start > ls {
                continue;
            }
            if re(&format!(r"\b{k}\b")).search(text, 0).is_some() {
                continue;
            }
            let after = slice(clean, end, block);
            let uses_after = re(&format!(r"(?<![\w.>]){v}\b")).search(after, 0).is_some();
            let written_after = re(&write_pattern(&v)).search(after, 0).is_some();
            let mut declaration = cs("\n  ");
            declaration.extend_from_slice(decl.type_(&part));
            declaration.push(' ');
            declaration.extend_from_slice(&key);
            declaration.push(';');
            let where_ = if source.len() > decl.end && source[decl.end..].contains(&'\n') {
                find_from(source, '\n', decl.end).unwrap()
            } else {
                decl.end
            };
            let swapper = re(&format!(r"(?<![\w.>]){v}\b"));
            let swap = |t: &[char]| sub(&swapper, &key, t, 0);
            let mut plan: Vec<(&str, bool)> = vec![];
            if uses_after && !written_after {
                plan.push((FAMILY, true));
            }
            plan.push(if uses_after { (LOOP_ONLY, false) } else { (FAMILY, false) });
            for (family, include_after) in plan {
                let mut body = swap(slice(source, ls, end));
                if include_after {
                    body.extend(swap(slice(source, end, block)));
                }
                let span_end = if include_after { block } else { end };
                let line_start = (rfind_before(clean, '\n', ls) + 1) as usize;
                let indent: Text = slice(clean, line_start, ls).iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
                let mut copy = key.clone();
                copy.extend(cs(" = "));
                copy.extend_from_slice(&var);
                copy.push(';');
                let mut line = copy.clone();
                line.push('\n');
                line.extend_from_slice(&indent);
                let mut heads: Vec<(usize, Text)> = vec![(ls, line.clone())];
                if let Some(before) = statement_start(clean, ls, part.opening) {
                    if !written_in(clean, &var, before, ls) {
                        heads.push((before, line.clone()));
                    }
                }
                for (position, line) in heads {
                    let first: Vec<(usize, usize, Text)> = if position == ls {
                        let mut b = line.clone();
                        b.extend_from_slice(&body);
                        vec![(where_, where_, declaration.clone()), (ls, span_end, b)]
                    } else {
                        vec![(where_, where_, declaration.clone()), (position, position, line), (ls, span_end, body.clone())]
                    };
                    out.push((family.to_string(), edit(source, &first)));
                }
            }
        }
    }
    let mut result: Vec<(String, Text)> = vec![];
    for (family, text) in out {
        if text != source && !result.iter().any(|(_, t)| *t == text) {
            result.push((family, text));
        }
    }
    result.truncate(LIMIT);
    let _ = (group, rstrip);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_invariant_key_copy.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(body: &str) -> Vec<String> {
        let src = format!("void f(s32 n, s32 p) {{\n    s32 i;\n    s32 v;\n    s32 k;\n\n    v = p;\n{body}}}\n");
        variants(&cs(&src), &cs("f")).into_iter().map(|(_, t)| st(&t)).filter(|t| t.contains("key = v;")).collect()
    }

    #[test]
    fn the_copy_follows_the_statement_that_sets_the_variable() {
        let k = kids("    v = g();\n    for (i = 0; i < 9; i++) {\n        h(v);\n    }\n");
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("v = g();\n    key = v;\n    for (i = 0; i < 9; i++) {\n        h(key);"), "{}", k[0]);
        let k = kids("    k = v++;\n    for (i = 0; i < 9; i++) {\n        h(v);\n    }\n");
        assert_eq!(k.len(), 1, "{k:?}");
        // another variable's statement still takes the copy above it too
        let k = kids("    k = 2;\n    for (i = 0; i < 9; i++) {\n        h(v);\n    }\n");
        assert_eq!(k.len(), 2, "{k:?}");
        assert!(k[1].contains("key = v;\n    k = 2;\n    for"), "{}", k[1]);
    }

    #[test]
    fn a_loop_that_is_an_unbraced_body_is_left_alone() {
        assert!(kids("    if (p)\n        for (i = 0; i < 9; i++) {\n            h(v);\n        }\n").is_empty());
        assert!(kids("    if (p) {\n        g();\n    } else for (i = 0; i < 9; i++) {\n        h(v);\n    }\n").is_empty());
    }
}
