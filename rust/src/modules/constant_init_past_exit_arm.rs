//! Rust-only repair: a local's constant assignment moved past the `if` right after it when that `if` always leaves
//! (returns or jumps away) and never reads the local.
//!
//! ```text
//! v = 1;                          if (r == 0) {
//! if (r == 0) {                       g = 1;
//!     g = 1;                 ->       return;
//!     return;                     }
//! }                               v = 1;
//! ```
//!
//! Both spellings do the same, but the constant's pseudo register is set before the branch in the first one, so GCC's
//! CSE reuses it for every `1` the exiting arm stores (`sw $s1, g` where the game's code builds a fresh `li $v1, 1`),
//! and the allocator sees a longer live range. In a 5,800-instruction N64 menu handler (SN GCC 2.8.1) sinking
//! `var = 1;` past the `if (result == 0) { ...; return; }` that followed it took the judge from 4885 to 3865: the
//! arm's stores and every register after it lined up with the game's.
//!
//! The assignment is `name = <integer literal>;` (a plain identifier on the left); the next statement is an `if`
//! with no `else` whose condition and body never name the identifier, and whose body always leaves (its last statement
//! is a `return`, `goto`, `break` or `continue`), and the identifier is one the function declares (a global's store
//! would be lost on the arm's path). Each such pair gives one child.
use super::arm_flow_kit::{block_exits, keyword_at, line_indent, matching, skip_ws, units, word_at};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "constant_init_past_exit_arm",
    families: &["constant_init_past_exit_arm"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "constant_init_past_exit_arm";
const LIMIT: usize = 24;

/// `name` when `clean[a..b]` is `name = <integer literal>;`.
fn constant_assignment(clean: &[char], a: usize, b: usize) -> Option<String> {
    let text: String = clean[a..b].iter().collect();
    let text = text.trim();
    let body = text.strip_suffix(';')?;
    let (left, right) = body.split_once('=')?;
    let (left, right) = (left.trim(), right.trim());
    if left.is_empty() || !left.chars().all(|c| c.is_alphanumeric() || c == '_') || left.chars().next()?.is_ascii_digit() {
        return None;
    }
    let digits = right.strip_prefix('-').unwrap_or(right);
    let digits = digits.trim_end_matches(['u', 'U', 'l', 'L']);
    let ok = !digits.is_empty()
        && (digits.chars().all(|c| c.is_ascii_digit())
            || (digits.len() > 2 && (digits.starts_with("0x") || digits.starts_with("0X")) && digits[2..].chars().all(|c| c.is_ascii_hexdigit())));
    ok.then(|| left.to_string())
}

/// Whether `clean[lo..hi]` names the identifier `name` as a whole word.
fn names(clean: &[char], lo: usize, hi: usize, name: &str) -> bool {
    let mut i = lo;
    while i < hi {
        if (clean[i].is_alphanumeric() || clean[i] == '_') && (i == 0 || !(clean[i - 1].is_alphanumeric() || clean[i - 1] == '_')) {
            let w = word_at(clean, i);
            if w == name {
                return true;
            }
            i += w.chars().count().max(1);
        } else {
            i += 1;
        }
    }
    false
}

/// Whether the `if` unit `(a, b)` has no `else` and a braced body that always leaves.
fn exiting_if(clean: &[char], a: usize, b: usize) -> bool {
    if !keyword_at(clean, a, "if") {
        return false;
    }
    let p = skip_ws(clean, a + 2);
    if clean.get(p) != Some(&'(') {
        return false;
    }
    let Some(pc) = matching(clean, p) else { return false };
    let o = skip_ws(clean, pc + 1);
    if clean.get(o) != Some(&'{') {
        return false;
    }
    let Some(close) = matching(clean, o) else { return false };
    // nothing after the body inside the unit: no `else`
    skip_ws(clean, close + 1) >= b && block_exits(clean, o + 1, close)
}

/// The locals the function's top-level body declares (`type name;`, `type *name = ...;`): only those can move, a
/// global's store must stay before the arm that returns.
fn locals(clean: &[char], lo: usize, hi: usize) -> Vec<String> {
    let Some(list) = units(clean, lo, hi) else { return vec![] };
    let mut out = vec![];
    for (a, b) in list {
        let text: String = clean[a..b].iter().collect();
        let Some(head) = text.trim().strip_suffix(';') else { continue };
        let head = head.split('=').next().unwrap_or("").trim();
        let words: Vec<&str> = head.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect();
        if words.len() < 2 || head.contains('(') || head.contains('[') {
            continue;
        }
        if matches!(words[0], "return" | "goto" | "if" | "while" | "for" | "do" | "switch" | "break" | "continue" | "case") {
            continue;
        }
        // the declared name is the last word, and every word before it reads as a type
        out.push(words[words.len() - 1].to_string());
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    let Some(body_end) = matching(clean, part.opening) else { return vec![] };
    let declared = locals(clean, part.opening + 1, body_end);
    let mut opens: Vec<usize> = (part.opening..part.end.min(clean.len())).filter(|&k| clean[k] == '{').collect();
    opens.sort();
    for k in opens {
        let Some(close) = matching(clean, k) else { continue };
        let Some(list) = units(clean, k + 1, close) else { continue };
        for w in list.windows(2) {
            let ((a, b), (c, d)) = (w[0], w[1]);
            let Some(var) = constant_assignment(clean, a, b) else { continue };
            if !declared.contains(&var) {
                continue;
            }
            if !exiting_if(clean, c, d) || names(clean, c, d, &var) {
                continue;
            }
            let indent = line_indent(source, c);
            let mut moved: Vec<char> = vec!['\n'];
            moved.extend(indent);
            moved.extend(source[a..b].iter().copied());
            let edits: Vec<Edit> = vec![(a, c, vec![]), (d, d, moved)];
            let child = edit(source, &edits);
            if child != source {
                out.push((cs(FAMILY), child));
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
        "constant_init_past_exit_arm.variants" => {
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
    fn the_constant_moves_past_the_exiting_arm() {
        let source = "void f(void) {\n    s32 v;\n    r = g();\n    v = 1;\n    if (r == 0) {\n        a = 1;\n        return;\n    }\n    if (r == v) {\n        b = r;\n    }\n}\n";
        let out = texts(source);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0], "void f(void) {\n    s32 v;\n    r = g();\n    if (r == 0) {\n        a = 1;\n        return;\n    }\n    v = 1;\n    if (r == v) {\n        b = r;\n    }\n}\n");
    }

    #[test]
    fn arms_that_read_it_fall_through_or_have_an_else_stay() {
        // a global (not declared here) keeps its store before the arm
        assert!(texts("void f(void) {\n    v = 1;\n    if (r == 0) {\n        a = 1;\n        return;\n    }\n}\n").is_empty());
        assert!(texts("void f(void) {\n    s32 v;\n    v = 1;\n    if (r == 0) {\n        a = v;\n        return;\n    }\n}\n").is_empty());
        assert!(texts("void f(void) {\n    v = 1;\n    if (r == 0) {\n        a = 1;\n    }\n}\n").is_empty());
        assert!(texts("void f(void) {\n    v = 1;\n    if (r == 0) {\n        return;\n    } else {\n        a = 2;\n    }\n}\n").is_empty());
        assert!(texts("void f(void) {\n    v = g();\n    if (r == 0) {\n        return;\n    }\n}\n").is_empty());
    }
}
