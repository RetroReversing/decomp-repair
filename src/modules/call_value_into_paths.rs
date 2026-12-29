//! Rust-only repair: m2c's `v = K;` in every arm of a structure and one `f(v);` after it, written as `f(K);` in each
//! arm. GCC made the one `jal` by cross-jumping the calls; with the variable it merges the constant loads too and the
//! arms collapse (a nested `switch` of 18 arms: 86 instructions against the target's 104, 2865 -> 1065).
//!
//! ```text
//!     switch (a) {                          switch (a) {
//!     case 1:                               case 1:
//!         if (b) { v = 0x31; }                  if (b) { f(0x31); }
//!         else { v = 0x34; }        ->          else { f(0x34); }
//!         break;                                break;
//!     default:                              default:
//!         v = 0x25;                             f(0x25);
//!     }                                     }
//!     f(v);
//! ```
//!
//! The program is the same: every path through the structure ends in the assignment (an `if` has its `else`, a `switch`
//! its `default`, a path that does not assign leaves the function), the value is a literal or an address that nothing
//! runs between, and the variable has no other use. The arms can be nested; a walk of the blocks, which no rule's
//! pattern can do.
//! `variants(source, name)`: one child per call and variable.
use super::csource::grp as group;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "call_value_into_every_path";
const LIMIT: usize = 8;
const DEPTH: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_value_into_paths",
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn skip(t: &[char], mut at: usize) -> usize {
    while at < t.len() && t[at].is_whitespace() {
        at += 1;
    }
    at
}

fn word_at(t: &[char], at: usize, word: &str) -> bool {
    let end = at + word.len();
    end <= t.len() && st(&t[at..end]) == word && !t.get(end).is_some_and(|c| c.is_alphanumeric() || *c == '_')
}

/// The end (exclusive) of the statement that starts at `at`, or None for one this walk does not read.
fn statement_end(t: &[char], at: usize, hi: usize) -> Option<usize> {
    if at >= hi {
        return None;
    }
    if t[at] == '{' {
        return close(t, at, '{', '}').filter(|&e| e <= hi);
    }
    for head in ["if", "switch", "while", "for"] {
        if word_at(t, at, head) {
            let open = skip(t, at + head.len());
            let paren = close(t, open, '(', ')')?;
            let mut end = statement_end(t, skip(t, paren), hi)?;
            if head == "if" && word_at(t, skip(t, end), "else") {
                end = statement_end(t, skip(t, skip(t, end) + 4), hi)?;
            }
            return Some(end);
        }
    }
    if word_at(t, at, "do") {
        return None;
    }
    let mut depth = 0i32;
    for i in at..hi {
        match t[i] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ';' if depth == 0 => return Some(i + 1),
            _ => {}
        }
    }
    None
}

/// The statements and labels of `t[lo..hi]` as spans; a label (`case 3:`, `default:`, `name:`) is a span of its own.
fn statements(t: &[char], lo: usize, hi: usize) -> Option<Vec<(usize, usize)>> {
    let mut out = vec![];
    let mut at = skip(t, lo);
    let label = re(r"(?:case\b[^:;{}?]*|default\s*|[A-Za-z_]\w*):(?!:)");
    while at < hi {
        let end = match label.match_at(&t[..hi], at) {
            Some(found) => found[1]?,
            None => statement_end(t, at, hi)?,
        };
        out.push((at, end));
        at = skip(t, end);
    }
    Some(out)
}

/// The `v = value;` statements that end every path through `spans` (a path that leaves the function needs none);
/// false when a path can reach what follows without one.
fn paths(t: &[char], spans: &[(usize, usize)], var: &str, depth: usize, out: &mut Vec<(usize, usize)>) -> bool {
    let Some(&(a, b)) = spans.last() else { return false };
    let earlier = &spans[..spans.len() - 1];
    // Nothing before the last statement may leave the structure around it: that path would skip the assignment.
    let leaves = re(r"(?<![\w.>])(?:break|continue|goto)\b");
    if earlier.iter().any(|&(a, b)| leaves.search(&t[a..b], 0).is_some()) || depth > DEPTH {
        return false;
    }
    let text = st(&t[a..b]);
    if word_at(t, a, "return") {
        return true;
    }
    if re(&format!(r"\A{var}\s*=(?!=)")).search(&t[a..b], 0).is_some() {
        out.push((a, b));
        return true;
    }
    if t[a] == '{' {
        return statements(t, a + 1, b - 1).is_some_and(|inner| paths(t, &inner, var, depth + 1, out));
    }
    if word_at(t, a, "if") {
        let Some(paren) = close(t, skip(t, a + 2), '(', ')') else { return false };
        let Some(then_end) = statement_end(t, skip(t, paren), b) else { return false };
        let other = skip(t, then_end);
        if !word_at(t, other, "else") {
            return false;
        }
        let arms = [(skip(t, paren), then_end), (skip(t, other + 4), b)];
        return arms.iter().all(|&arm| t[arm.0] != ';' && paths(t, &[arm], var, depth + 1, out));
    }
    if word_at(t, a, "switch") {
        let Some(paren) = close(t, skip(t, a + 6), '(', ')') else { return false };
        let body = skip(t, paren);
        if t.get(body) != Some(&'{') || !text.ends_with('}') {
            return false;
        }
        let Some(inner) = statements(t, body + 1, b - 1) else { return false };
        return cases(t, &inner, var, depth, out);
    }
    false
}

/// A `switch` body: it has a `default`, and each group of statements either ends the switch with the assignment before
/// its `break` (or is the last), or returns.
fn cases(t: &[char], inner: &[(usize, usize)], var: &str, depth: usize, out: &mut Vec<(usize, usize)>) -> bool {
    let is_label = |&(a, b): &(usize, usize)| t[b - 1] == ':' || word_at(t, a, "case") && t[b - 1] == ':';
    if !inner.iter().any(|&(a, _)| word_at(t, a, "default")) || !inner.first().is_some_and(is_label) {
        return false;
    }
    let mut group_: Vec<(usize, usize)> = vec![];
    for (i, span) in inner.iter().enumerate() {
        if is_label(span) {
            if !group_.is_empty() {
                return false; // the group above falls into this one
            }
            continue;
        }
        let breaks = word_at(t, span.0, "break");
        if !breaks {
            group_.push(*span);
        }
        let last = i + 1 == inner.len();
        if breaks || last || word_at(t, span.0, "return") {
            if !paths(t, &group_, var, depth + 1, out) {
                return false;
            }
            group_.clear();
        }
    }
    group_.is_empty() && !inner.last().is_some_and(is_label)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out: Vec<(Text, Text)> = vec![];
    // `f(..);` or `x = f(..);` right after a closing brace
    let call = re_m(r"(?<=\})\s*\n[ \t]*(?=(?:[A-Za-z_][\w.>\[\]-]*[ \t]*=[ \t]*)?[A-Za-z_]\w*[ \t]*\()");
    for hit in finditer(&call, clean, part.opening + 1, part.end) {
        let Some(start) = hit[1] else { continue };
        let Some(open) = clean[start..].iter().position(|&c| c == '(').map(|p| start + p) else { continue };
        let Some(paren) = close(clean, open, '(', ')') else { continue };
        if clean.get(paren) != Some(&';') {
            continue;
        }
        if re(r"\A(?:[^=;]*=\s*)?(?:if|while|for|switch|return|sizeof)\b").search(&clean[start..open + 1], 0).is_some() {
            continue;
        }
        // the structure is the statement of the same block that ends just before the call
        let Some(block) = enclosing(clean, part.opening, start) else { continue };
        let Some(spans) = statements(clean, block + 1, start) else { continue };
        let Some(&structure) = spans.last() else { continue };
        for found in finditer(&re(r"(?<![\w.>&])([A-Za-z_]\w*)(?=\s*[,)])"), clean, open + 1, paren) {
            let Some(word) = group(clean, &found, 1) else { continue };
            let var = st(word);
            let at = found[2].unwrap_or(0);
            // only a whole argument
            let before = clean[..at].iter().rposition(|c| !c.is_whitespace()).map(|i| clean[i]);
            if !matches!(before, Some('(' | ',')) {
                continue;
            }
            let escaped = st(&escape(word));
            let declaration = re_m(&format!(
                r"^[ \t]*(?:s32|u32|int|long|unsigned|(?:[A-Za-z_]\w*[ \t]*\*+))[ \t]*{escaped}[ \t]*;[ \t]*\n"
            ));
            let Some(declared) = declaration.search(&clean[part.opening..part.end], 0) else { continue };
            let mut leaves = vec![];
            if !paths(clean, &[structure], &escaped, 0, &mut leaves) || leaves.is_empty() {
                continue;
            }
            // the declaration, the assignments and this argument are all the variable's uses
            let uses = re(&format!(r"(?<![\w.>]){escaped}(?!\w)")).find_all(&clean[part.opening..part.end]).len();
            if uses != leaves.len() + 2 {
                continue;
            }
            let value = re(&format!(
                r"\A{escaped}\s*=\s*(-?(?:0x[0-9A-Fa-f]+|\d+)[uU]?|&[A-Za-z_]\w*)\s*;\Z"
            ));
            let mut edits: Vec<Edit> = vec![];
            for &(a, b) in &leaves {
                let Some(found_value) = value.match_at(&clean[a..b], 0) else { break };
                let (x, y) = (a + found_value[2].unwrap(), a + found_value[3].unwrap());
                let mut text: Text = source[start..at].to_vec();
                text.extend_from_slice(&source[x..y]);
                text.extend_from_slice(&source[at + var.len()..paren + 1]);
                edits.push((a, b, text));
            }
            if edits.len() != leaves.len() {
                continue;
            }
            let line = clean[..start].iter().rposition(|&c| c == '\n').map_or(start, |p| p + 1);
            let line_end = clean[paren..].iter().position(|&c| c == '\n').map_or(paren + 1, |p| paren + p + 1);
            edits.push((line, line_end, vec![]));
            edits.push((
                part.opening + declared[0].unwrap(),
                part.opening + declared[1].unwrap(),
                vec![],
            ));
            let text = edit(source, &edits);
            if text != source && !out.iter().any(|(_, t)| *t == text) {
                out.push((cs(FAMILY), text));
            }
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

/// The `{` of the innermost block that holds `at`.
fn enclosing(t: &[char], opening: usize, at: usize) -> Option<usize> {
    let mut stack = vec![];
    for (i, c) in t.iter().enumerate().take(at).skip(opening) {
        match c {
            '{' => stack.push(i),
            '}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    stack.pop()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_value_into_paths.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "void f(s32 a, s32 b) {
    s32 v;

    if (a != 1) {
        switch (b) {
        case 2:
        case 3:
            v = 0x31;
            break;
        default:
            if (b) {
                v = 0x34;
            } else {
                v = 0x37;
            }
            break;
        }
    } else {
        v = 0x25;
    }
    g(v);
    D = 1;
}
";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn every_path_calls_with_its_own_value() {
        let out = texts(DRAFT);
        assert_eq!(out.len(), 1);
        for value in ["0x31", "0x34", "0x37", "0x25"] {
            assert!(out[0].contains(&format!("g({value});")), "{}", out[0]);
        }
        assert!(!out[0].contains("g(v)") && !out[0].contains("s32 v;") && out[0].contains("    }\n    D = 1;"));
    }

    #[test]
    fn declines_where_a_path_or_a_use_would_change() {
        for source in [
            // no `default`, no `else`: a path reaches the call with no value
            DRAFT.replace("        default:\n", "        case 4:\n"),
            DRAFT.replace("    } else {\n        v = 0x25;\n    }", "    }"),
            // another reader, a value that is computed, a narrow variable
            DRAFT.replace("D = 1;", "D = v;"),
            DRAFT.replace("v = 0x25;", "v = h();"),
            DRAFT.replace("s32 v;", "u8 v;"),
            // a case that falls into the next one
            DRAFT.replace("v = 0x31;\n            break;\n", "v = 0x31;\n"),
            // a break before the assignment leaves the switch without one
            DRAFT.replace("v = 0x31;", "if (a) { break; }\n            v = 0x31;"),
        ] {
            assert!(texts(&source).is_empty(), "{source}");
        }
    }
}
