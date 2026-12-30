//! entry_web_split.py: a local set and finished with before the function's first loop, and set afresh inside it, gets a local of its own.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, span};
use super::wave5_l_util::*;
use super::arm_flow_kit::{matching, skip_ws};
use super::cs;

const FAMILY: &str = "entry_web_split";

fn fresh(clean: &[char], name: &[char]) -> Option<Text> {
    for suffix in ["_entry", "_0", "_1", "_2"] {
        let mut c = name.to_vec();
        c.extend(cs(suffix));
        if re(&format!(r"\b{}\b", esc(&c))).search(clean, 0).is_none() {
            return Some(c);
        }
    }
    None
}

/// Whether the loop's own value is the only one `local` can be read with from the loop on. Its first assignment there
/// must not read it, and a read after the loop needs a `do` at the function's own level that assigns it at its body's
/// top level: a `while`, `for` or guarded `do` may run no time and leave the entry value to be read.
fn set_again_before_every_read(clean: &[char], local: &[char], inside: &[Vec<Option<usize>>], body_start: usize, loop_start: usize, end: usize) -> bool {
    let depth = |from: usize, to: usize| clean[from..to].iter().map(|&c| (c == '{') as i64 - (c == '}') as i64).sum::<i64>();
    let first = inside[0][1].unwrap();
    let statement = first + clean[first..end].iter().position(|&c| c == ';').unwrap_or(0);
    let token = re(&format!(r"(?<![\w.>]){}\b", esc(local)));
    if token.search(&clean[..statement], first).is_some() {
        return false;
    }
    let Some(open) = clean[loop_start..end].iter().position(|&c| c == '(' || c == '{').map(|at| loop_start + at) else { return false };
    let is_do = clean[open] == '{';
    let body = if is_do {
        open
    } else {
        let Some(close) = matching(clean, open) else { return false };
        skip_ws(clean, close + 1)
    };
    let close = if clean.get(body) == Some(&'{') { matching(clean, body) } else { None };
    let Some(close) = close else { return false };
    let after: Vec<usize> = inside.iter().filter_map(|m| m[0]).filter(|&at| at > close).collect();
    // the `while (...)` of a `do` is still the loop's
    let condition = if is_do { clean[close..end].iter().position(|&c| c == ';').map_or(end, |at| close + at) } else { close };
    after.iter().all(|&at| at < condition) || is_do && depth(body_start, loop_start) == 0 && depth(body, inside[0][0].unwrap()) == 1
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body_start = part.opening + 1;
    let limited = &clean[..part.end.min(clean.len())];
    let Some(lp) = re(r"\b(?:for|while)\s*\(|\bdo\s*\{").search(limited, body_start) else { return vec![] };
    let loop_start = lp[0].unwrap();
    let decl_re = re_m(&format!(
        r"^([ \t]*)((?:(?:unsigned|signed|const|volatile|struct)\s+)*{IDENT}[\s*]+?)({IDENT})\s*;[ \t]*$"));
    let assign = re(r"\s*=(?!=)");
    let mut out = vec![];
    for decl in finditer(&decl_re, clean, body_start, loop_start) {
        let local = group(clean, &decl, 3);
        let ty = group(clean, &decl, 2);
        let stripped = rstrip(lstrip(ty));
        if ["return", "goto", "break", "continue"].iter().any(|k| k.chars().eq(stripped.iter().cloned())) {
            continue;
        }
        let token = re(&format!(r"(?<![\w.>]){}\b", esc(local)));
        let before = finditer(&token, clean, decl[1].unwrap(), loop_start);
        let inside = finditer(&token, clean, loop_start, part.end);
        if before.is_empty() || inside.is_empty() {
            continue;
        }
        // `*p = v;` stores through `p`, it does not set it: an assignment of the local starts its statement
        let starts = |at: usize| matches!(rstrip(&clean[..at]).last(), Some('{' | '}' | ';' | ':' | ')'));
        let cast = |at: usize| rstrip(&clean[..at]).last() == Some(&'*');
        if !starts(before[0][0].unwrap()) || !starts(inside[0][0].unwrap()) || cast(inside[0][0].unwrap()) {
            continue;
        }
        if assign.match_at(&clean[before[0][1].unwrap()..], 0).is_none() {
            continue;
        }
        if assign.match_at(&clean[inside[0][1].unwrap()..], 0).is_none() {
            continue;
        }
        if !set_again_before_every_read(clean, local, &inside, body_start, loop_start, part.end) {
            continue;
        }
        let Some(fresh) = fresh(clean, local) else { continue };
        let mut text: Text = cs("\n");
        text.extend_from_slice(group(clean, &decl, 1));
        text.extend_from_slice(ty);
        if !ty.ends_with(&['*']) {
            text.truncate(text.len() - (ty.len() - rstrip(ty).len()));
            text.push(' ');
        }
        text.extend_from_slice(&fresh);
        text.push(';');
        let mut edits = vec![(decl[1].unwrap(), decl[1].unwrap(), text)];
        for m in &before {
            edits.push((m[0].unwrap(), m[1].unwrap(), fresh.clone()));
        }
        out.push((FAMILY.to_string(), edit(source, &edits)));
    }
    let _ = (slice, span);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "entry_web_split.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_read_after_a_loop_that_may_not_run_keeps_its_entry_value() {
        let split = |body: &str| !variants(&cs(&format!("void f(f32 *p) {{\n    f32 v;\n\n    v = p[0];\n    g(v);\n{body}}}\n")), &cs("f")).is_empty();
        assert!(split("    do {\n        v = h();\n    } while (v > 0.0f);\n    g(v);\n"));
        assert!(split("    while (p[1] > 0.0f) {\n        v = h();\n        g(v);\n    }\n"));
        assert!(!split("    while (p[1] > 0.0f) {\n        v = h();\n    }\n    g(v);\n"));
        assert!(!split("    if (p[1] > 0.0f) {\n        do {\n            v = h();\n        } while (v > 0.0f);\n    }\n    g(v);\n"));
        assert!(!split("    do {\n        v = v + 1.0f;\n    } while (v < 4.0f);\n"));
    }
}
