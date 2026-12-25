//! Rust-only repair: an `if`/`else` whose two arms are one body, written once.
//!
//! ```text
//! if (c) { T = E; a = x + T * y; f(a); }        if (c) { T = E; } else { T = 0.0f; }
//! else   { b = x + 0.0f * y; f(b); }      ->    a = x + T * y; f(a);
//! ```
//!
//! m2c copies the whole tail into both arms when the target only keeps a different value in one register: the else
//! arm reads a constant where the then arm reads the local `T`, and every other difference is the name of a
//! temporary used in that arm alone. In an N64 racing game (KMC GCC 2.7.2) writing the body once took m2c's draft from
//! 5035 to 2150. Arms of equal length that differ only in such names are written once with no `if` left, when the
//! test has no call or write in it. At most one child per pair of arms, and `LIMIT` in all.
use std::collections::HashMap;

use super::arm_flow_kit::{has_label, line_indent, matching, skip_ws, units};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "alpha_equivalent_arms";
const LIMIT: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

struct Token {
    text: String,
    at: usize,
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The words, numbers and punctuation characters of `clean[lo..hi]`.
fn tokens(clean: &[char], lo: usize, hi: usize) -> Vec<Token> {
    let mut out = vec![];
    let mut i = lo;
    while i < hi {
        let c = clean[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        if word(c) {
            let number = c.is_ascii_digit();
            while j < hi && (word(clean[j]) || number && clean[j] == '.') {
                j += 1;
            }
        }
        out.push(Token { text: clean[i..j].iter().collect(), at: i });
        i = j;
    }
    out
}

fn identifier(t: &str) -> bool {
    t.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
}

fn number(t: &str) -> bool {
    t.chars().next().is_some_and(|c| c.is_ascii_digit())
}

/// Whether `name` is declared as a plain scalar or pointer local of the function, and its address is never taken.
fn plain_local(clean: &[char], lo: usize, hi: usize, name: &str) -> bool {
    let body: String = clean[lo..hi].iter().collect();
    let decl = re(&format!(r"(?m)^[ \t]*(?!return\b|goto\b|else\b)[A-Za-z_]\w*(?:[ \t]+[A-Za-z_]\w*)*[ \t*]+{name}[ \t]*;"));
    let address = re(&format!(r"(?<![\w)\]])(?<!&)&[ \t]*{name}\b"));
    let body = cs(&body);
    decl.search(&body, 0).is_some() && address.search(&body, 0).is_none()
}

/// Whether `name` occurs in the function's body only inside `lo..hi` and in its own declaration, and is written
/// before it is read there.
fn arm_only(all: &[Token], lo: usize, hi: usize, name: &str) -> bool {
    let mut first = None;
    let mut outside = 0;
    for (i, t) in all.iter().enumerate() {
        if t.text != name {
            continue;
        }
        if t.at >= lo && t.at < hi {
            first.get_or_insert(i);
        } else {
            outside += 1;
        }
    }
    let written = first.is_some_and(|i| {
        all.get(i + 1).is_some_and(|t| t.text == "=") && all.get(i + 2).is_some_and(|t| t.text != "=")
    });
    outside == 1 && written
}

/// The literal the second arm reads where the first reads `value`, when the two token runs are otherwise the same
/// but for a one-to-one renaming of locals each used in its own arm alone.
#[allow(clippy::too_many_arguments)]
fn alike(
    clean: &[char],
    function: (usize, usize),
    all: &[Token],
    first: (usize, usize),
    second: (usize, usize),
    value: Option<&str>,
) -> Option<Option<String>> {
    let a = tokens(clean, first.0, first.1);
    let b = tokens(clean, second.0, second.1);
    if a.len() != b.len() || a.is_empty() {
        return None;
    }
    let (mut forward, mut back): (HashMap<&str, &str>, HashMap<&str, &str>) = (HashMap::new(), HashMap::new());
    let mut literal: Option<String> = None;
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        let (x, y) = (x.text.as_str(), y.text.as_str());
        if value == Some(x) {
            let writes = a.get(i + 1).is_some_and(|t| t.text == "=") && a.get(i + 2).is_some_and(|t| t.text != "=");
            if writes || !number(y) || literal.as_deref().is_some_and(|l| l != y) {
                return None;
            }
            literal = Some(y.to_string());
            continue;
        }
        if !identifier(x) || !identifier(y) {
            if x != y {
                return None;
            }
            continue;
        }
        if *forward.entry(x).or_insert(y) != y || *back.entry(y).or_insert(x) != x {
            return None;
        }
    }
    if value.is_some() != literal.is_some() {
        return None;
    }
    for (&x, &y) in &forward {
        if x == y {
            continue;
        }
        for (name, arm) in [(x, first), (y, second)] {
            if !plain_local(clean, function.0, function.1, name) || !arm_only(all, arm.0, arm.1, name) {
                return None;
            }
        }
    }
    Some(literal)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let else_before = re(r"\belse\s*$");
    let mut all: Option<Vec<Token>> = None;
    let mut out = vec![];
    for m in finditer(&re(r"(?<![\w.])if\s*\("), clean, lo, hi) {
        let start = m[0].unwrap();
        if else_before.search(&clean[..start], 0).is_some() {
            continue;
        }
        let p = skip_ws(clean, start + 2);
        let Some(cond) = matching(clean, p) else { continue };
        let open1 = skip_ws(clean, cond + 1);
        if clean.get(open1) != Some(&'{') {
            continue;
        }
        let Some(close1) = matching(clean, open1) else { continue };
        let kw = skip_ws(clean, close1 + 1);
        if !super::arm_flow_kit::keyword_at(clean, kw, "else") {
            continue;
        }
        let open2 = skip_ws(clean, kw + 4);
        if clean.get(open2) != Some(&'{') {
            continue;
        }
        let Some(close2) = matching(clean, open2) else { continue };
        let (Some(one), Some(two)) = (units(clean, open1 + 1, close1), units(clean, open2 + 1, close2)) else { continue };
        if two.is_empty() || (one.len() != two.len() && one.len() != two.len() + 1) {
            continue;
        }
        if has_label(clean, open1 + 1, close1) || has_label(clean, open2 + 1, close2) {
            continue;
        }
        // a declaration in an arm would have to move with its block
        let declares = re(r"^(?!return\b|goto\b)[A-Za-z_]\w*[ \t*]+[A-Za-z_]");
        if one.iter().chain(&two).any(|&(a, b)| declares.search(&clean[a..b], 0).is_some()) {
            continue;
        }
        let lead = one.len() - two.len();
        let mut value = None;
        if lead == 1 {
            let head: String = clean[one[0].0..one[0].1].iter().collect();
            let t: String = head.chars().take_while(|&c| word(c)).collect();
            let rest = head[t.len()..].trim_start();
            if !identifier(&t) || !rest.starts_with('=') || rest.starts_with("==") || !plain_local(clean, lo, hi, &t) {
                continue;
            }
            value = Some(t);
        }
        let all = all.get_or_insert_with(|| tokens(clean, lo, hi));
        let first = (one[lead].0, one[one.len() - 1].1);
        let second = (two[0].0, two[two.len() - 1].1);
        let Some(literal) = alike(clean, (lo, hi), all, first, second, value.as_deref()) else { continue };
        let indent: String = line_indent(source, start).into_iter().collect();
        let inner: String = line_indent(source, one[0].0).into_iter().collect();
        // the body loses one level of indentation
        let step = inner.strip_prefix(&indent).unwrap_or("");
        let body: String = source[first.0..first.1].iter().collect();
        let body = body
            .split('\n')
            .map(|l| l.strip_prefix(step).unwrap_or(l))
            .collect::<Vec<_>>()
            .join("\n");
        let text = match (&value, literal) {
            (Some(t), Some(l)) => {
                let test: String = source[start..=cond].iter().collect();
                let head: String = source[one[0].0..one[0].1].iter().collect();
                format!("{test} {{\n{inner}{head}\n{indent}}} else {{\n{inner}{t} = {l};\n{indent}}}\n{indent}{body}")
            }
            _ => {
                let test: String = clean[p + 1..cond].iter().collect();
                if re(r"[A-Za-z_]\w*\s*\(|\+\+|--|(?<![=!<>])=(?!=)").search(&cs(&test), 0).is_some() {
                    continue;
                }
                body
            }
        };
        let edits: Vec<Edit> = vec![(start, close2 + 1, cs(&text))];
        out.push((cs(FAMILY), edit(source, &edits)));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "alpha_equivalent_arms.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn writes_the_shared_body_once_after_the_value() {
        let source = "void f(f32 k) {\n    f32 t;\n    f32 a;\n    f32 b;\n    if (k > 0.0f) {\n        t = k * 2.0f;\n        a = base + (t * step);\n        out = a;\n    } else {\n        b = base + (0.0f * step);\n        out = b;\n    }\n}\n";
        assert_eq!(
            texts(source),
            vec!["void f(f32 k) {\n    f32 t;\n    f32 a;\n    f32 b;\n    if (k > 0.0f) {\n        t = k * 2.0f;\n    } else {\n        t = 0.0f;\n    }\n    a = base + (t * step);\n    out = a;\n}\n"]
        );
    }

    #[test]
    fn drops_the_test_when_only_names_differ() {
        let source = "void f(int k) {\n    int a;\n    int b;\n    if (k) {\n        a = g;\n        out = a;\n    } else {\n        b = g;\n        out = b;\n    }\n}\n";
        assert_eq!(texts(source), vec!["void f(int k) {\n    int a;\n    int b;\n    a = g;\n    out = a;\n}\n"]);
    }

    #[test]
    fn leaves_arms_that_differ_or_temps_read_later() {
        assert!(texts("void f(int k) {\n    if (k) {\n        out = 1;\n    } else {\n        out = 2;\n    }\n}\n").is_empty());
        assert!(texts("void f(int k) {\n    int a;\n    int b;\n    if (k) {\n        a = g;\n    } else {\n        b = g;\n    }\n    h(b);\n}\n").is_empty());
    }
}
