//! default_arm_goto.py: a default value assigned before a guarded lookup, written as the `else` arm the guard's skip
//! jumps into (`goto` a label in the else arm).
use super::pattern_repairs::blank_tail;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice, span, IDENT};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "default_arm_goto";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    &rstrip(t)[a.min(rstrip(t).len())..]
}

fn contains_sub(h: &[char], n: &[char]) -> bool {
    n.is_empty() || h.windows(n.len()).any(|w| w == n)
}

/// `variants(source, name)`: up to six children (duplicates dropped).
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let default = re(&format!(r"({IDENT})\s*=(?!=)\s*([-\w.]+)\s*;"));
    let test = re(r"\s*if\s*\(\s*([\w.\->]+)\s*(!=|==)\s*([\w\-]+)\s*\)\s*\{");
    let last_re = re(&format!(
        r"(if\s*\(([^;{{}}]+)\)\s*)(?:\{{\s*({IDENT})\s*=(?!=)\s*([^;{{}}]+);\s*\}}|({IDENT})\s*=(?!=)\s*([^;{{}}]+);)\s*$"
    ));
    let starts = re(r"(?:^|(?<=[;}]))\s*(if\s*\()");
    let mut result: Vec<(String, Text)> = vec![];
    for hit in finditer(&default, clean, part.opening + 1, part.end) {
        let (h0, h1) = span(&hit, 0);
        let var = group(clean, &hit, 1);
        if let Some(&c) = rstrip(&clean[..h0]).last() {
            if !";{}".contains(c) {
                continue;
            }
        }
        if var == chars("return") || var == chars("else") {
            continue;
        }
        let Some(guard) = test.match_at(clean, h1) else { continue };
        let opening = guard[1].unwrap() - 1;
        let Some(stop) = close(clean, opening, '{', '}') else { continue };
        if stop == 0 {
            continue;
        }
        let inner = slice(clean, opening + 1, stop - 1);
        let mut last: Option<(usize, Vec<Option<usize>>)> = None;
        for m in starts.find_all(inner).iter().rev() {
            let at = span(m, 1).0;
            if let Some(tail) = last_re.match_at(inner, at) {
                last = Some((at, tail));
                break;
            }
        }
        let Some((at, tail)) = last else { continue };
        let (variable, value_raw) = if tail[6].is_some() {
            (group(inner, &tail, 3), group(inner, &tail, 4))
        } else {
            (group(inner, &tail, 5), group(inner, &tail, 6))
        };
        let value = strip(value_raw);
        let vs: String = variable.iter().collect();
        if variable != var || re(&format!(r"\b{vs}\b")).search(&inner[..at], 0).is_some() {
            continue;
        }
        let label = format!("__repair_default_{vs}");
        if contains_sub(source, &chars(&label)) {
            continue;
        }
        let skipped = if group(clean, &guard, 2) == chars("!=") { "==" } else { "!=" };
        let indent: String = {
            let m = blank_tail(&clean[..h0]);
            clean[span(&m, 0).0..span(&m, 0).1].iter().collect()
        };
        let base = opening + 1;
        let body: String = rstrip(&source[base..base + at]).iter().collect();
        let (a, b) = (group(clean, &guard, 1).iter().collect::<String>(), group(clean, &guard, 3).iter().collect::<String>());
        let t: String = strip(group(inner, &tail, 2)).iter().collect();
        let value: String = value.iter().collect();
        let k: String = group(clean, &hit, 2).iter().collect();
        let replacement = format!(
            "if ({a} {skipped} {b}) {{\n{indent}    goto {label};\n{indent}}}\n{indent}{{{body}\n{indent}}}\n{indent}if ({t}) {{\n{indent}    {vs} = {value};\n{indent}}} else {{\n{label}:\n{indent}    {vs} = {k};\n{indent}}}"
        );
        let item = (FAMILY.to_string(), edit(source, &[(h0, stop, chars(&replacement))]));
        if !result.contains(&item) {
            result.push(item);
        }
    }
    result.truncate(6);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "default_arm_goto.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
