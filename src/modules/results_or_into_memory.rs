//! Results gathered in a local and then ORed into memory, written in one statement.
//!
//! ```text
//! a = f(..); a |= g(..); *hit |= a;    ->    *hit |= f(..) | g(..);
//! a |= b; a |= c; *hit |= a;           ->    *hit |= a | b | c;
//! ```
//!
//! With the local, the pointer is loaded after both calls and the sum lives in the local's register, which every other use of
//! that local shares. In one statement the results have registers of their own. A function often has both forms, so each place is a
//! child, and all of them together is the last.
//!
//! The local must not be read afterwards. No JSON rule: `never_read_after` refuses a site in front of a label, and these stand in
//! the arms of a `switch`, where only the liveness over its `case`s and `break`s can tell.
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{close_paren, finditer, re, Edit};
use super::scoped_locals::read;
use super::{cs, RustRepairMeta};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "results_or_into_memory";
const LIMIT: usize = 24;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "results_or_into_memory",
    families: &["results_or_into_memory"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

/// A call that is all of the expression from `at` to its `;`: its span and the place past the `;`.
fn whole_call(clean: &[char], at: usize) -> Option<((usize, usize), usize)> {
    let skip = |mut k: usize| {
        while k < clean.len() && py_isspace(clean[k]) {
            k += 1;
        }
        k
    };
    let at = skip(at);
    let m = re(&format!(r"{IDENT}\s*\(")).match_at(clean, at)?;
    let end = close_paren(clean, m[1].unwrap() - 1)?;
    let stop = skip(end);
    (clean.get(stop) == Some(&';')).then_some(((at, end), stop + 1))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(l) = read(source, name) else { return vec![] };
    let clean = &l.part.clean;
    let into = r"\s*(\*\s*[A-Za-z_]\w*|[A-Za-z_]\w*->[A-Za-z_]\w*)\s*\|=\s*([A-Za-z_]\w*)\s*;";
    let mut edits: Vec<Edit> = vec![];
    for m in finditer(&re(&format!(r"(?<![\w.>*&])({IDENT})\s*(\|?=)(?!=)")), clean, l.part.opening, l.part.end) {
        let (from, var) = (m[0].unwrap(), m[2].unwrap()..m[3].unwrap());
        let before = (0..from).rev().find(|&k| !py_isspace(clean[k])).map_or('{', |k| clean[k]);
        let Some(v) = l.known(&clean[var.clone()], from).filter(|&v| !l.vars[v].pinned) else { continue };
        if !matches!(before, ';' | '{' | '}' | ':') {
            continue;
        }
        let me: String = clean[var.clone()].iter().collect();
        let gathered = clean[m[4].unwrap()] == '|';
        // the first of the two statements, then `v |= ..;`
        let first = if gathered { None } else { whole_call(clean, m[1].unwrap()) };
        let text = |s: (usize, usize)| source[s.0..s.1].iter().collect::<String>();
        let (sum, next) = if gathered {
            let Some(two) = re(&format!(r"\s*({IDENT})\s*;\s*{me}\s*\|=\s*({IDENT})\s*;")).match_at(clean, m[1].unwrap()) else { continue };
            (format!("{me} | {} | {}", text((two[2].unwrap(), two[3].unwrap())), text((two[4].unwrap(), two[5].unwrap()))), two[1].unwrap())
        } else {
            let Some((a, past)) = first else { continue };
            let Some(or) = re(&format!(r"\s*{me}\s*\|=")).match_at(clean, past) else { continue };
            let Some((b, past)) = whole_call(clean, or[1].unwrap()) else { continue };
            // the calls read no value of the local itself
            if l.of(v).any(|k| (a.0 <= k.0 && k.0 < a.1) || (b.0 <= k.0 && k.0 < b.1)) {
                continue;
            }
            (format!("{} | {}", text(a), text(b)), past)
        };
        let Some(end) = re(into).match_at(clean, next).filter(|e| clean[e[4].unwrap()..e[5].unwrap()] == clean[var.clone()]) else { continue };
        let last = l.step_at(end[4].unwrap());
        if last.is_none_or(|s| l.steps[s].live_out.contains(&v)) {
            continue;
        }
        edits.push((from, end[1].unwrap(), cs(&format!("{} |= {sum};", text((end[2].unwrap(), end[3].unwrap()))))));
    }
    let mut out: Vec<(Text, Text)> = edits.iter().take(LIMIT).map(|e| (cs(FAMILY), edit(source, std::slice::from_ref(e)))).collect();
    if edits.len() > 1 {
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "results_or_into_memory.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(body: &str) -> Vec<String> {
        variants(&cs(&format!("void f(u32 *hit, s32 k) {{\n    s32 a, b, c;\n{body}\n}}\n")), &cs("f")).into_iter().map(|t| t.1.into_iter().collect()).collect()
    }

    #[test]
    fn two_calls_in_the_arms_of_a_switch() {
        let out = all("    switch (k) {\n    case 1:\n        a = g(&b); a |= h(k, (c)); *hit |= a;\n        break;\n    case 2:\n        a = h(k, 1); a |= g(&b); *hit |= a;\n        break;\n    }");
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("*hit |= g(&b) | h(k, (c));") && out[0].contains("a = h(k, 1);"), "{}", out[0]);
        assert!(!out[2].contains("a ="), "{}", out[2]);
    }

    #[test]
    fn gathered_locals_and_a_value_read_later() {
        assert!(all("    a = g(0); b = g(1); c = g(2);\n    a |= b;\n    a |= c;\n    *hit |= a;")[0].contains("*hit |= a | b | c;"));
        assert!(all("    a = g(0); a |= g(1); *hit |= a; h(a, 0);").is_empty());
        assert!(all("    a = g(0); a |= g(a); *hit |= a;").is_empty());
    }
}
