//! Rust-only repair: m2c's `||` test with a `goto` into its `else` store, written as an early return.
//!
//! m2c reads two stores that the compiler cross-jumped into one as
//! `if (A || (v = E, v == 0)) { if (C) { v = F; goto L; } } else { L: S = v; }`. The source stored and returned:
//! `if (!A) { v = E; if (v != 0) { S = v; return; } } if (C) { v = F; S = v; }`. The `return` gives the join before
//! `C` two ways in, so agbcc's cse stops carrying a copy of a parameter across it: a local alias of the parameter read
//! only in `C` then stays a copy of its own (`adds r2, r0, #0; adds r1, r2, #0` and `ldr r0, [r1, #0x58]` after the
//! join). With cse following the one-entry label the alias was propagated away, and with no alias the early return
//! changed nothing. A 25-instruction GBA function (`old_agbcc -mthumb-interwork -O2`): 110 with either alone, exact
//! with both.
//!
//! Only in a `void` function whose body ends with that `if`. Children: the early return with each pointer parameter
//! that `C` reads aliased in `C`, then the early return alone.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shared_store_early_return",
    families: &["shared_store_early_return"],
    needs: &["source", "name"],
    order: 22,
    lanes: &["draft", "beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "shared_store_early_return";
const ALIASES: usize = 3;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The index of the bracket that closes the one at `open`.
fn closing(t: &[char], open: usize) -> Option<usize> {
    let (a, b) = if t[open] == '(' { ('(', ')') } else { ('{', '}') };
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate().skip(open) {
        if c == a {
            depth += 1;
        } else if c == b {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn skip(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn word_at(t: &[char], i: usize, word: &str) -> Option<usize> {
    let end = i + word.chars().count();
    (end <= t.len() && s(&t[i..end]) == word).then_some(end)
}

/// A `(..)` or `{..}` starting at the next non-space of `i`: `(open, close)`.
fn block(t: &[char], i: usize, bracket: char) -> Option<(usize, usize)> {
    let open = skip(t, i);
    (t.get(open) == Some(&bracket)).then_some(())?;
    Some((open, closing(t, open)?))
}

/// Byte offset of the last `||` outside every bracket.
fn last_or(text: &str) -> Option<usize> {
    let mut depth = 0i64;
    let mut at = None;
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '|' if depth == 0 && text[i..].starts_with("||") => at = Some(i),
            _ => {}
        }
    }
    at
}

fn unwrapped(text: &str) -> String {
    let mut t: Text = cs(text.trim());
    while t.first() == Some(&'(') && closing(&t, 0) == Some(t.len() - 1) {
        t = cs(s(&t[1..t.len() - 1]).trim());
    }
    s(&t)
}

/// The test's opposite: `a != b` and `a == b` swap, anything else takes `!(..)`.
fn negated(test: &str) -> String {
    let test = unwrapped(test);
    let t = cs(&test);
    let mut depth = 0i64;
    let mut found = vec![];
    for i in 0..t.len() {
        match t[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '!' | '=' if depth == 0 && t.get(i + 1) == Some(&'=') && !(i > 0 && "<>=!".contains(t[i - 1])) => found.push(i),
            '&' | '|' | '?' | ',' if depth == 0 => return format!("!({test})"),
            _ => {}
        }
    }
    match found.as_slice() {
        [i] => {
            let mut out = t.clone();
            out[*i] = if t[*i] == '!' { '=' } else { '!' };
            s(&out)
        }
        _ => format!("!({test})"),
    }
}

struct Shape {
    at: (usize, usize),
    first: String,
    local: String,
    loaded: String,
    store: String,
    test: (usize, usize),
    value: String,
}

fn shape(source: &[char], t: &[char], at: usize, end: usize) -> Option<Shape> {
    let (open, close) = block(t, word_at(t, at, "if")?, '(')?;
    let condition = s(&t[open + 1..close]);
    let bar = last_or(&condition)?;
    let first = unwrapped(&condition[..bar]);
    let second = unwrapped(&condition[bar + 2..]);
    let second = cs(&second);
    let parts = re(&format!(r"^({IDENT})\s*=(?!=)\s*(.+?)\s*,\s*\(*\s*\1\s*==\s*0\s*\)*$")).search(&second, 0)?;
    let local = s(group(&second, &parts, 1));
    // The loaded expression keeps its own text, which may hold commas inside a macro.
    let loaded = s(group(&second, &parts, 2));
    let (then_open, then_close) = block(t, close + 1, '{')?;
    let inner = word_at(t, skip(t, then_open + 1), "if")?;
    let (test_open, test_close) = block(t, inner, '(')?;
    let (body_open, body_close) = block(t, test_close + 1, '{')?;
    if skip(t, body_close + 1) != then_close {
        return None;
    }
    let body = &t[body_open + 1..body_close];
    let jump = re(&format!(r"^\s*{local}\s*=(?!=)\s*([^;]+);\s*goto\s+({IDENT})\s*;\s*$")).search(body, 0)?;
    let value = s(slice(source, body_open + 1 + span(&jump, 1).0, body_open + 1 + span(&jump, 1).1));
    let label = s(group(body, &jump, 2));
    let (else_open, else_close) = block(t, word_at(t, skip(t, then_close + 1), "else")?, '{')?;
    let other = &t[else_open + 1..else_close];
    let target = re(&format!(r"^\s*{label}\s*:\s*([^;{{}}]+?)\s*=(?!=)\s*{local}\s*;\s*$")).search(other, 0)?;
    let store = s(slice(source, else_open + 1 + span(&target, 1).0, else_open + 1 + span(&target, 1).1));
    // The last statement of the body, so returning early is the same as falling out.
    if skip(t, else_close + 1) < end {
        return None;
    }
    if finditer(&re(&format!(r"\b{label}\b")), t, 0, t.len()).len() != 2 {
        return None;
    }
    Some(Shape {
        at: (at, else_close + 1),
        first: s(slice(source, open + 1, open + 1 + condition[..bar].chars().count())),
        local,
        loaded,
        store,
        test: (test_open + 1, test_close),
        value,
    })
}

fn rewrite(source: &[char], shape: &Shape, indent: &str, test: &str) -> Text {
    let Shape { local, loaded, store, value, .. } = shape;
    let i = indent;
    let text = format!(
        "if ({}) {{\n{i}    {local} = {loaded};\n{i}    if ({local} != 0) {{\n{i}        {store} = {local};\n{i}        return;\n{i}    }}\n{i}}}\n{i}if ({test}) {{\n{i}    {local} = {value};\n{i}    {store} = {local};\n{i}}}",
        negated(&shape.first)
    );
    cs(&text)
}

/// `(declared type, name)` of the pointer parameters of `name`.
fn pointers(clean: &[char], name: &[char], opening: usize) -> Vec<(String, String)> {
    let head = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*$", s(&escape(name)))).search(&clean[..opening], 0);
    let Some(head) = head else { return vec![] };
    s(group(&clean[..opening], &head, 1))
        .split(',')
        .filter_map(|p| {
            let p = p.trim();
            let at = p.rfind('*')?;
            let word = p[at + 1..].trim();
            let named = !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            named.then(|| (p[..=at].trim().to_string(), word.to_string()))
        })
        .collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let Some(end) = closing(t, part.opening) else { return vec![] };
    let top = part.opening + 1;
    let returns_nothing = re(&format!(r"\bvoid\s+{}\s*\(", s(&escape(name))));
    if finditer(&returns_nothing, t, 0, top).is_empty() {
        return vec![];
    }
    let Some(found) = finditer(&re(r"\bif\b"), t, top, end).into_iter().find_map(|m| shape(source, t, span(&m, 0).0, end)) else {
        return vec![];
    };
    // Only at the function body's own depth.
    let depth = t[top..found.at.0].iter().fold(0i64, |d, &c| d + i64::from(c == '{') - i64::from(c == '}'));
    if depth != 0 {
        return vec![];
    }
    let line = t[..found.at.0].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let indent: String = t[line..found.at.0].iter().take_while(|c| c.is_whitespace()).collect();
    let test = s(slice(source, found.test.0, found.test.1));
    let plain = rewrite(source, &found, &indent, &test);
    let mut out: Vec<(Text, Text)> = vec![];
    for (kind, parameter) in pointers(t, name, part.opening).into_iter().take(ALIASES) {
        let word = re(&format!(r"\b{parameter}\b"));
        let read = cs(&test);
        if finditer(&word, &read, 0, read.len()).is_empty() {
            continue;
        }
        let Some(n) = (0..64).find(|n| finditer(&re(&format!(r"\balias{n}_\b")), t, 0, t.len()).is_empty()) else { continue };
        let alias = format!("alias{n}_");
        let mut renamed = read.clone();
        for m in finditer(&word, &read, 0, read.len()).iter().rev() {
            let (a, b) = span(m, 0);
            renamed.splice(a..b, cs(&alias));
        }
        let body = rewrite(source, &found, &indent, &s(&renamed));
        let declaration = format!("\n    {kind}{}{alias} = {parameter};", if kind.ends_with('*') { "" } else { " " });
        out.push((cs(FAMILY), edit(source, &[(top, top, cs(&declaration)), (found.at.0, found.at.1, body)])));
    }
    out.push((cs(FAMILY), edit(source, &[(found.at.0, found.at.1, plain)])));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_store_early_return.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const DRAFT: &str = "void f(void *a) {\n    s32 t;\n    s32 v;\n\n    t = M(a, 0x50) - 1;\n    M(a, 0x50) = t;\n    if ((t != 0) || (v = M(a, 0x94), (v == 0))) {\n        if (M(a, 0x58) & 1) {\n            v = M(a, 0x24);\n            goto block_4;\n        }\n    } else {\nblock_4:\n        M(a, 0x20) = v;\n    }\n}\n";

    #[test]
    fn returns_early_and_reads_the_parameter_through_an_alias_after_the_join() {
        let out = run(DRAFT);
        assert_eq!(out[0], "void f(void *a) {\n    void *alias0_ = a;\n    s32 t;\n    s32 v;\n\n    t = M(a, 0x50) - 1;\n    M(a, 0x50) = t;\n    if (t == 0) {\n        v = M(a, 0x94);\n        if (v != 0) {\n            M(a, 0x20) = v;\n            return;\n        }\n    }\n    if (M(alias0_, 0x58) & 1) {\n        v = M(a, 0x24);\n        M(a, 0x20) = v;\n    }\n}\n");
        assert!(out[1].contains("    if (M(a, 0x58) & 1) {\n") && !out[1].contains("alias0_"));
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn leaves_a_value_returning_function_and_a_body_that_goes_on() {
        assert!(run(&DRAFT.replace("void f(", "s32 f(")).is_empty());
        assert!(run(&DRAFT.replace("    }\n}\n", "    }\n    g();\n}\n")).is_empty());
    }
}
