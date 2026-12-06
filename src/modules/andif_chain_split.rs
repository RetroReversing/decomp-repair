//! andif_chain_split: an `else`-free `if (c1 && c2 && ... && cn) { body }` with three or more top-level conjuncts,
//! split at one `&&` into two nested `if`s: `if (c1 && ... && ck) { if (ck+1 && ... && cn) { body } }`.
//!
//! Why: GCC 2.7.2's `fold` turns adjacent cheap `&&` operands (`x != K`, a global `== 0`) into a branch-free `&`
//! of two set-on-compare results (`xori; sltu; xori; sltu; and; beqz`). A source that wrote one of those tests as its
//! own nested `if` keeps a separate branch there (`lh; bnez; li; beq`), and the pairing of the remaining tests moves
//! with it. `nested_guard` only splits a condition with exactly one `&&`; a long state filter (ten conjuncts in an
//! N64 player-input handler) needed its cut after the eighth, before a global test (910 -> 0 under `-O2 -g`).
//! The pass that pairs them is `fold` (fold-const.c, TRUTH_ANDIF_EXPR with simple operands): a hypothesis read from
//! the output and one controlled function, not traced through the compiler source.
use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "andif_chain_split",
    families: &["andif_chain_split"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// A condition with more conjuncts than this is not split at every place (children stay bounded).
const MAX_CHILDREN: usize = 16;

/// The index after the `)` matching the `(` at `open`, in blanked text.
fn close_paren(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// The index after the `}` matching the `{` at `open`, in blanked text.
fn close_brace(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The positions of the top-level `&&` in `cond` (blanked), or None when it also has a top-level `||` or `?`
/// (splitting would change what the condition means).
fn and_cuts(cond: &[char]) -> Option<Vec<usize>> {
    let (mut depth, mut cuts) = (0i64, vec![]);
    let mut i = 0;
    while i < cond.len() {
        let c = cond[i];
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            let next = cond.get(i + 1).copied();
            if c == '&' && next == Some('&') {
                cuts.push(i);
                i += 2;
                continue;
            }
            if (c == '|' && next == Some('|')) || c == '?' {
                return None;
            }
        }
        i += 1;
    }
    Some(cuts)
}

fn trim(t: &[char]) -> &[char] {
    let mut a = 0;
    let mut b = t.len();
    while a < b && t[a].is_whitespace() {
        a += 1;
    }
    while b > a && t[b - 1].is_whitespace() {
        b -= 1;
    }
    &t[a..b]
}

/// One line's leading blanks.
fn indent_at(source: &[char], at: usize) -> Vec<char> {
    let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(span) = find(source, name) else { return Vec::new() };
    let clean = blank(source);
    let Some(open) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Vec::new() };
    let Some(end) = close_brace(&clean, open) else { return Vec::new() };
    let mut out = Vec::new();
    let mut i = open;
    while i + 2 < end && out.len() < MAX_CHILDREN {
        let at_if = clean[i] == 'i'
            && clean[i + 1] == 'f'
            && (i == 0 || !is_ident(clean[i - 1]))
            && !is_ident(clean[i + 2]);
        if !at_if {
            i += 1;
            continue;
        }
        let if_at = i;
        i += 2;
        let mut p = i;
        while p < end && clean[p].is_whitespace() {
            p += 1;
        }
        // `else if` chains are left alone: the split would need the `else` to move too.
        let before = trim(&clean[..if_at]);
        if p >= end || clean[p] != '(' || before.ends_with(&cs("else")) {
            continue;
        }
        let Some(cond_end) = close_paren(&clean, p) else { continue };
        let mut b = cond_end;
        while b < end && clean[b].is_whitespace() {
            b += 1;
        }
        if b >= end || clean[b] != '{' {
            continue;
        }
        let Some(block_end) = close_brace(&clean, b) else { continue };
        let mut after = block_end;
        while after < end && clean[after].is_whitespace() {
            after += 1;
        }
        if clean[after..].starts_with(&cs("else")) && !clean.get(after + 4).copied().map_or(false, is_ident) {
            continue;
        }
        let cond = &clean[p + 1..cond_end - 1];
        let Some(cuts) = and_cuts(cond) else { continue };
        if cuts.len() < 2 {
            continue; // one `&&`: nested_guard's shape
        }
        let raw = &source[p + 1..cond_end - 1];
        let ind = indent_at(source, if_at);
        let body = &source[b + 1..block_end - 1];
        for &cut in &cuts {
            if out.len() >= MAX_CHILDREN {
                break;
            }
            let first = trim(&raw[..cut]);
            let second = trim(&raw[cut + 2..]);
            let mut text: Vec<char> = source[..if_at].to_vec();
            text.extend(cs("if ("));
            text.extend_from_slice(first);
            text.extend(cs(") {\n"));
            text.extend_from_slice(&ind);
            text.extend(cs("    if ("));
            text.extend_from_slice(second);
            text.extend(cs(") {"));
            text.extend_from_slice(body);
            text.extend(cs("}\n"));
            text.extend_from_slice(&ind);
            text.push('}');
            text.extend_from_slice(&source[block_end..]);
            out.push((cs("andif_chain_split"), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "andif_chain_split.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        let s: Vec<char> = src.chars().collect();
        variants(&s, &cs(name)).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    /// The N64 player-input handler's state filter: the match cut it before the last test, after the global.
    #[test]
    fn splits_a_long_state_filter_at_each_and() {
        let src = "void f(s16 *a) {\n    s16 st = a[1];\n    if (st != 0x900 && st != 0xB00 && D_1 == 0 && st != 0xA00) {\n        a[2] = 0;\n    }\n    a[3] = 1;\n}\n";
        let out = run(src, "f");
        assert_eq!(out.len(), 3);
        assert!(out[2].contains(
            "if (st != 0x900 && st != 0xB00 && D_1 == 0) {\n        if (st != 0xA00) {\n        a[2] = 0;\n    }\n    }\n    a[3] = 1;"
        ));
        assert!(out[0].contains("if (st != 0x900) {\n        if (st != 0xB00 && D_1 == 0 && st != 0xA00) {"));
    }

    #[test]
    fn leaves_else_or_and_two_term_conditions_alone() {
        let with_else = "void f(int a, int b, int c) {\n    if (a && b && c) {\n        g();\n    } else {\n        h();\n    }\n}\n";
        assert!(run(with_else, "f").is_empty());
        let with_or = "void f(int a, int b, int c) {\n    if (a && b || c && a) {\n        g();\n    }\n}\n";
        assert!(run(with_or, "f").is_empty());
        let two = "void f(int a, int b) {\n    if (a && b) {\n        g();\n    }\n}\n";
        assert!(run(two, "f").is_empty());
        let elseif = "void f(int a, int b, int c) {\n    if (a) {\n    } else if (a && b && c) {\n        g();\n    }\n}\n";
        assert!(run(elseif, "f").is_empty());
    }

    #[test]
    fn nested_parentheses_and_calls_keep_their_ands() {
        let src = "void f(int a, int b) {\n    if ((a && b) && g(a && b) && b) {\n        h();\n    }\n}\n";
        let out = run(src, "f");
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("if ((a && b)) {\n        if (g(a && b) && b) {"));
    }
}
