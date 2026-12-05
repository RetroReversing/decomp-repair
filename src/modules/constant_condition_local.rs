//! Rust-only repair: the constant an `if (v == K)` chain head compares with, set in a local just before the test.
//!
//! `one = 1; if (screen == one) { ... sel = 1; ... } else if (screen == 2) ...` is the same program as the literal, but
//! the local's `one = 1` is the first insn of the block, so the scheduler issues the constant's `li` before the
//! `lui`/`lw` of the compared value instead of just before the branch. In a 5,800-instruction N64 menu handler
//! (SN GCC 2.8.1 `-O2`) a back-button chain of 20 `else if (screen == K)` arms, whose `1` lives in `$a3` through the
//! chain, needed it: reorg then copied that `li $a3, 1` into the delay slots of both branches into the chain, as the
//! target has: 420 -> 20. (Why the `li` moves: inferred from the dumps, not checked in the compiler source.)
//!
//! One child per `if (v == K)` that does not follow `else` (a chain's head), K a small decimal: `NAME = K;` before
//! the `if`, the test reading `NAME`, `s32 NAME;` declared at the top of the function.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "constant_condition_local",
    families: &["constant_condition_local"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "constant_condition_local";
const LIMIT: usize = 32;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn word_at(t: &[char], i: usize, w: &str) -> bool {
    let w: Vec<char> = w.chars().collect();
    i + w.len() <= t.len()
        && t[i..i + w.len()] == *w
        && (i == 0 || !ident_char(t[i - 1]))
        && t.get(i + w.len()).is_none_or(|c| !ident_char(*c))
}

fn skip_ws(t: &[char], mut i: usize, end: usize) -> usize {
    while i < end && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// One past the bracket matching the opener at `i`.
fn close(t: &[char], i: usize, end: usize) -> Option<usize> {
    let (open, shut) = (t[i], if t[i] == '(' { ')' } else { '}' });
    let mut depth = 0i64;
    for k in i..end {
        if t[k] == open {
            depth += 1;
        } else if t[k] == shut {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

fn ident(t: &str) -> bool {
    !t.is_empty() && t.chars().all(ident_char) && !t.chars().next().unwrap().is_ascii_digit()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    let local = (0..).map(|n| if n == 0 { "k_".to_string() } else { format!("k{n}_") }).find(|w| {
        let w: Vec<char> = w.chars().collect();
        !(0..t.len()).any(|i| i + w.len() <= t.len() && t[i..i + w.len()] == *w && (i == 0 || !ident_char(t[i - 1])))
    });
    let Some(local) = local else { return vec![] };
    let mut found: Vec<(usize, Text)> = vec![];
    for i in top..end {
        if !word_at(t, i, "if") {
            continue;
        }
        // Not an `else if`: the previous word is not `else`.
        let mut b = i;
        while b > top && t[b - 1].is_whitespace() {
            b -= 1;
        }
        if b >= 4 && s(&t[b - 4..b]) == "else" {
            continue;
        }
        let p = skip_ws(t, i + 2, end);
        if t.get(p) != Some(&'(') {
            continue;
        }
        let Some(pc) = close(t, p, end) else { continue };
        let cond = s(&t[p + 1..pc - 1]);
        let Some((lhs, rhs)) = cond.split_once("==") else { continue };
        let (lhs, rhs) = (lhs.trim(), rhs.trim());
        let lhs_plain = lhs.trim_start_matches("(s32)").trim_start_matches("(u32)").trim();
        if !ident(lhs_plain) || rhs.is_empty() || rhs.len() > 3 || !rhs.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let k_at = p + 1 + cond.rfind(rhs).unwrap();
        // The indentation of the `if`'s line.
        let line = (top..i).rev().find(|&k| t[k] == '\n').map(|k| k + 1).unwrap_or(i);
        let indent: String = t[line..i].iter().take_while(|c| c.is_whitespace()).collect();
        let lead = if line == i - indent.len() { format!("{local} = {rhs};\n{indent}") } else { format!("{local} = {rhs}; ") };
        let edits = vec![
            (top, top, cs(&format!("\n    s32 {local};"))),
            (i, i, cs(&lead)),
            (k_at, k_at + rhs.len(), cs(&local)),
        ];
        // How many `else if (LHS ==` arms follow in this chain: long chains first.
        let pattern = format!("else if ({lhs} ==");
        // The end of the block that holds the `if`: the chain cannot run past it.
        let mut depth = 0i64;
        let mut stop = end;
        for (k, c) in t.iter().enumerate().take(end).skip(i) {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth < 0 {
                        stop = k;
                        break;
                    }
                }
                _ => {}
            }
        }
        let mut arms = 0;
        let mut at = pc;
        while let Some(k) = s(&t[at..stop]).find(&pattern) {
            arms += 1;
            at += s(&t[at..stop])[..k].chars().count() + pattern.chars().count();
            if arms > 64 {
                break;
            }
        }
        if arms >= 1 {
            found.push((arms, edit(source, &edits)));
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().take(LIMIT).map(|(_, child)| (cs(FAMILY), child)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_condition_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_the_chain_heads_constant_in_a_local() {
        let src = "void f(void) {\n    if (a) {\n        if (screen == 1) {\n            sel = 1;\n        } else if (screen == 2) {\n            sel = 1;\n        }\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        assert_eq!(
            s(&res[0].1),
            "void f(void) {\n    s32 k_;\n    if (a) {\n        k_ = 1;\n        if (screen == k_) {\n            sel = 1;\n        } else if (screen == 2) {\n            sel = 1;\n        }\n    }\n}\n"
        );
    }

    #[test]
    fn leaves_other_tests() {
        let src = "void f(void) {\n    if (screen == x) { sel = 1; }\n    if (screen < 2) { sel = 1; }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
