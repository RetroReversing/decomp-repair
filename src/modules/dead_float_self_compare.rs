//! dead_float_self_compare: dead float tests, `if ((v - (v * p)) == (v - (v * p))) {}`, after an assignment to a float
//! local, built from a float local that is live there and a float parameter (or second local).
//!
//! IDO's ugen hands `$f4 $f6 $f8 $f10` out first in, first out. A self-comparison makes it emit arithmetic that as1
//! deletes, so the queue moves without an instruction. A large N64 vehicle animation update (IDO 5.3 -O2) had every
//! instruction and integer register right and those four registers permuted from one row on; two such tests after
//! one assignment matched it (1340 -> 0). The cause is read from ugen listings of that one function: a hypothesis
//! for any other. Placement matters (after the next call the same tests moved a store), so each place is its own child.
//!
//! A module and not a JSON rule: the operands are picked from the locals live at each place and tried in pairs, and a
//! rule's sites can't enumerate combinations of names.
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "dead_float_self_compare";
const LIMIT: usize = 160;
const LOCALS: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 171,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Where `name` stands as a variable (not a member) in `text`.
fn mentions(text: &[char], name: &[char]) -> Vec<usize> {
    let n = name.len();
    (0..text.len().saturating_sub(n - 1))
        .filter(|&i| {
            text[i..i + n] == *name
                && (i == 0 || (!is_word(text[i - 1]) && text[i - 1] != '.' && !(i >= 2 && text[i - 2] == '-' && text[i - 1] == '>')))
                && (i + n == text.len() || !is_word(text[i + n]))
        })
        .collect()
}

/// The float names declared by `pattern` in `text`, comma lists included.
fn names(text: &[char], pattern: &str) -> Vec<Vec<char>> {
    let mut out = Vec::new();
    for m in re(pattern).find_all(text) {
        let (a, b) = span(&m, 1);
        for part in text[a..b].split(|&c| c == ',') {
            let name: Vec<char> = part.iter().copied().filter(|&c| is_word(c)).collect();
            if !name.is_empty() {
                out.push(name);
            }
        }
    }
    out
}

/// Each statement `local = ...;` at a statement's start: (which local, just past its `;`).
fn assignments(body: &[char], locals: &[Vec<char>]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (k, name) in locals.iter().enumerate() {
        for at in mentions(body, name) {
            let starts = (0..at).rev().find(|&i| !body[i].is_whitespace()).map_or(true, |i| matches!(body[i], ';' | '{' | '}'));
            let mut j = at + name.len();
            while j < body.len() && body[j].is_whitespace() {
                j += 1;
            }
            if !starts || body.get(j) != Some(&'=') || body.get(j + 1) == Some(&'=') {
                continue;
            }
            if let Some(end) = (j..body.len()).find(|&i| matches!(body[i], ';' | '{' | '}')) {
                if body[end] == ';' {
                    out.push((k, end + 1));
                }
            }
        }
    }
    out.sort_by_key(|&(_, end)| end);
    out
}

fn test_of(expr: &str) -> String {
    format!("if (({expr}) == ({expr})) {{}}")
}

fn insert(part: &View, source: &[char], end: usize, line: &str) -> Option<Vec<char>> {
    // `end` is in the body; the new line goes after the statement's own line
    let at = part.opening + 1 + end;
    let newline = (at..source.len()).find(|&i| source[i] == '\n')?;
    let start = (0..at).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1);
    let indent: String = source[start..].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
    let text: Vec<char> = format!("{indent}{line}\n").chars().collect();
    Some(edit(source, &[(newline + 1, newline + 1, text)]))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    let locals = names(body, r"\b(?:f32|float)\s+([A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)\s*;");
    if locals.is_empty() {
        return vec![];
    }
    let head_start = (0..part.opening).rev().find(|&i| matches!(part.clean[i], ';' | '}')).map_or(0, |i| i + 1);
    let params = names(&part.clean[head_start..part.opening], r"\b(?:f32|float)\s+([A-Za-z_]\w*)\s*(?=[,)])");
    let assigned = assignments(body, &locals);
    let text = |n: &[char]| n.iter().collect::<String>();
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for (index, &(_, end)) in assigned.iter().enumerate() {
        // the locals set by here and read later, the most recently set first
        let mut live: Vec<usize> = Vec::new();
        for &(k, _) in assigned[..=index].iter().rev() {
            if !live.contains(&k) && mentions(&body[end..], &locals[k]).len() > 0 {
                live.push(k);
            }
        }
        live.truncate(LOCALS);
        let mut pairs: Vec<(String, String)> = Vec::new();
        for &v in &live {
            for p in params.iter().take(2) {
                pairs.push((text(&locals[v]), text(p)));
            }
            if params.is_empty() {
                for &w in live.iter().filter(|&&w| w != v) {
                    pairs.push((text(&locals[v]), text(&locals[w])));
                }
            }
        }
        for (v, p) in pairs {
            let product = test_of(&format!("{v} - ({v} * {p})"));
            let sum = test_of(&format!("2.0f - ({v} + {p})"));
            for line in [format!("{product} {sum}"), product.clone(), sum.clone()] {
                let Some(next) = insert(&part, source, end, &line) else { continue };
                if !out.iter().any(|(_, t)| *t == next) {
                    out.push((cs(FAMILY), next));
                }
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_float_self_compare.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn tests_a_live_local_and_a_parameter_after_an_assignment() {
        let src = "void f(O *o, f32 step) {\n    f32 len;\n    f32 alt;\n    len = get(o);\n    if (len != 0.0f) {\n        alt = len * 0.5f;\n        o->a = alt;\n        o->b = len * step;\n    }\n}\n";
        let out = one(src);
        let want = "        alt = len * 0.5f;\n        if ((len - (len * step)) == (len - (len * step))) {} if ((2.0f - (len + step)) == (2.0f - (len + step))) {}\n";
        assert!(out.iter().any(|t| t.contains(want)), "{out:?}");
    }

    #[test]
    fn needs_a_float_local_read_later() {
        assert!(one("void f(s32 *o) {\n    s32 k;\n    k = 1;\n    o[0] = k;\n}\n").is_empty());
        assert!(one("void f(O *o, f32 step) {\n    f32 len;\n    len = get(o);\n}\n").is_empty());
    }
}
