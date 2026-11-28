//! wrapped_call_float_sum_local.py: a float sum passed to a call inside `do { } while (0)` wrappers, hoisted into an
//! `f32` local set before the wrappers. `variants` returns `None` where the Python slices with a `-1` end (a cast's
//! parenthesis that never closes): the caller keeps the Python.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, rstrip, slice, slice_from, span};
use super::cs;

const FAMILY: &str = "wrapped_call_float_sum_local";
type Text = Vec<char>;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `_closing(text, at)`: the index of the `)` that balances the `(` at `at`, `None` for the Python's `-1`.
fn closing(text: &[char], at: usize) -> Option<usize> {
    let mut depth: i64 = 0;
    for i in at..text.len() {
        depth += (text[i] == '(') as i64 - (text[i] == ')') as i64;
        if depth == 0 {
            return Some(i);
        }
    }
    None
}

/// `_top_plus(text)`: the index of the one top-level `+` that is no `++` or exponent sign.
fn top_plus(text: &[char]) -> Option<usize> {
    let (mut depth, mut at) = (0i64, vec![]);
    for (i, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        let prev = if i == 0 { None } else { Some(text[i - 1]) };
        if depth == 0 && c == '+' && !matches!(prev, Some('+') | Some('e') | Some('E')) && text.get(i + 1) != Some(&'+') {
            at.push(i);
        }
    }
    if at.len() == 1 { Some(at[0]) } else { None }
}

fn fresh(clean: &[char]) -> Option<Text> {
    for name in ["sx", "sum", "fx", "fsum"] {
        if re(&format!(r"\b{name}\b")).search(clean, 0).is_none() {
            return Some(cs(name));
        }
    }
    None
}

fn count(t: &[char], needle: &str) -> usize {
    let n = cs(needle);
    let (mut c, mut i) = (0, 0);
    while i + n.len() <= t.len() {
        if t[i..i + n.len()] == n[..] {
            c += 1;
            i += n.len();
        } else {
            i += 1;
        }
    }
    c
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let pattern = re(&format!(
        r"(?P<open>(?:do\s*\{{\s*)+)(?P<call>{IDENT}\s*\((?P<args>[^;{{}}]*)\)\s*;)(?P<close>(?:\s*\}}\s*while\s*\(\s*0\s*\)\s*;)+)"
    ));
    let (g_open, g_call, g_args, g_close) = (pattern.names["open"], pattern.names["call"], pattern.names["args"], pattern.names["close"]);
    let cast_rx = re(r"(?:\(\s*\w+\s*\)\s*){1,2}\(");
    let float = re(r"\d+\.\d*f\b|\d+\.\d*[eE][-+]?\d+f\b");
    let mut out: Vec<Text> = vec![];
    for hit in finditer(&pattern, clean, part.opening, part.end) {
        let depth = count(group(clean, &hit, g_open), "do");
        if count(group(clean, &hit, g_close), "while") != depth {
            continue;
        }
        let Some(local) = fresh(clean) else { break };
        let args = group(clean, &hit, g_args).to_vec();
        let args_at = span(&hit, g_args).0;
        let call_span = span(&hit, g_call);
        for cast in finditer(&cast_rx, &args, 0, args.len()) {
            let start = args_at + cast[1].unwrap() - 1;
            let end = closing(clean, start)?;
            let inner = slice(source, start + 1, end);
            if inner.contains(&'?') || float.search(inner, 0).is_none() {
                continue;
            }
            let Some(cut) = top_plus(slice(clean, start + 1, end)) else { continue };
            let left = strip(&inner[..cut]).to_vec();
            let right = strip(slice_from(inner, cut + 1)).to_vec();
            let mut call = slice(source, call_span.0, start).to_vec();
            call.extend(&local);
            call.extend_from_slice(slice(source, end + 1, call_span.1));
            for (a, b) in [(&left, &right), (&right, &left)] {
                let mut levels = vec![depth, depth.saturating_sub(1).max(1)];
                levels.sort();
                levels.dedup();
                levels.reverse();
                for level in levels {
                    let mut wrapped = cs(&"do { ".repeat(level));
                    wrapped.extend(&call);
                    wrapped.extend(cs(&" } while (0);".repeat(level)));
                    let mut text = cs("{ f32 ");
                    text.extend(&local);
                    text.extend(cs(" = "));
                    text.extend(a);
                    text.extend(cs(" + "));
                    text.extend(b);
                    text.extend(cs("; "));
                    text.extend(wrapped);
                    text.extend(cs(" }"));
                    let mut full = slice(source, 0, hit[0].unwrap()).to_vec();
                    full.extend(text);
                    full.extend_from_slice(slice_from(source, hit[1].unwrap()));
                    out.push(full);
                }
            }
        }
    }
    let mut seen: Vec<Text> = vec![];
    for c in out {
        if !seen.contains(&c) {
            seen.push(c);
        }
    }
    Some(seen.into_iter().filter(|c| c != source).map(|c| (cs(FAMILY), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "wrapped_call_float_sum_local.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
