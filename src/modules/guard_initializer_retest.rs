//! Rust-only repair: a local set from a side-effect-free expression and then tested on its own, rewritten to test the
//! expression and set the local inside the guarded block.
//!
//! ```text
//! s32 cnt = (u32) n << 16;              if ((u32) n << 16) {
//! if (cnt) {                     ->         s32 cnt = (u32) n << 16;
//!     ... cnt >> 16 ...                     ... cnt >> 16 ...
//! }                                     }
//! ```
//!
//! The program is the same when the local is not read after the block. What changes is the RTL (hypothesis, from the
//! dumps of one SN64 GCC 2.7.2 function): written first, the local is the value the branch tests, so the shift is
//! computed straight into the local's register. Written as the test, the shift goes to a temporary that the branch
//! reads, and the local is a copy of it in the guarded block; the copy fills the branch's delay slot
//! (`sll $v0,..; beqz $v0; move $v1,$v0`), which is what the game's code has. The assignment form
//! (`cnt = e; if (cnt) {`, the local declared earlier) gets the same child.
//! A display-list path builder (548 instructions, SN64 GCC 2.7.2 -O1) went 805 -> 675 with this step alone; no
//! other family's child reached it.
use super::cs;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guard_initializer_retest",
    families: &["guard_initializer_retest"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guard_initializer_retest";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The index of the `}` closing the `{` at `open`, in blanked text.
fn closing(clean: &[char], open: usize, end: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (k, &c) in clean.iter().enumerate().take(end.min(clean.len())).skip(open) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// Whether `name` occurs as a whole identifier in `text`.
fn mentions(text: &[char], name: &str) -> bool {
    let name: Vec<char> = name.chars().collect();
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut k = 0;
    while k + name.len() <= text.len() {
        if text[k..k + name.len()] == name[..]
            && (k == 0 || !word(text[k - 1]))
            && (k + name.len() == text.len() || !word(text[k + name.len()]))
        {
            return true;
        }
        k += 1;
    }
    false
}

/// An expression that can be evaluated twice: no call, assignment, increment or comma.
fn pure(expr: &str) -> bool {
    let t = expr.trim();
    if t.is_empty() || t.contains("++") || t.contains("--") || t.contains(',') {
        return false;
    }
    let chars: Vec<char> = t.chars().collect();
    for (k, &c) in chars.iter().enumerate() {
        if c == '=' {
            let prev = if k > 0 { chars[k - 1] } else { ' ' };
            let next = chars.get(k + 1).copied().unwrap_or(' ');
            if next != '=' && !matches!(prev, '=' | '!' | '<' | '>') {
                return false;
            }
        }
        if c == '(' && k > 0 && (chars[k - 1].is_ascii_alphanumeric() || chars[k - 1] == '_') {
            // `f(` is a call; a cast `(u32)` or grouping `(` follows an operator or space.
            let start = chars[..k].iter().rposition(|&d| !(d.is_ascii_alphanumeric() || d == '_')).map_or(0, |p| p + 1);
            let word: String = chars[start..k].iter().collect();
            if word != "sizeof" {
                return false;
            }
        }
    }
    true
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    // `T v = e; if (v) {` (group 1 the type, may be empty for the assignment form).
    let pat = re(&format!(
        r"(?:\b((?:(?:const|volatile|signed|unsigned|struct)\s+)*{IDENT}(?:\s*\*+\s*|\s+))?)\b({IDENT})\s*=\s*([^;{{}}]+?)\s*;\s*if\s*\(\s*\2\s*\)\s*\{{"
    ));
    for m in finditer(&pat, clean, part.opening + 1, part.end) {
        if out.len() >= LIMIT {
            break;
        }
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        // The match must start a statement.
        let before = clean[..start].iter().rposition(|c| !c.is_whitespace());
        if let Some(p) = before {
            if !matches!(clean[p], ';' | '{' | '}' | ')') {
                continue;
            }
        }
        let ty = if m[2].is_some() { st(group(clean, &m, 1)).trim().to_string() } else { String::new() };
        if matches!(ty.as_str(), "return" | "else" | "case" | "goto" | "do") {
            continue;
        }
        let var = st(group(clean, &m, 2));
        let expr = st(&source[m[6].unwrap()..m[7].unwrap()]);
        if mentions(&expr.chars().collect::<Vec<_>>(), &var) || !pure(&expr) {
            continue;
        }
        let open = end - 1;
        let Some(close) = closing(clean, open, part.end) else { continue };
        // Not read after the block (an `else` included): the local's value there would change.
        if mentions(&clean[close + 1..part.end], &var) {
            continue;
        }
        let decl = if ty.is_empty() { format!("{var} = {expr};") } else { format!("{ty} {var} = {expr};") };
        let repl = format!("if ({expr}) {{\n{decl}");
        let cand = edit(source, &[(start, end, cs(&repl))]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_initializer_retest.variants" => {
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
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn declaration_moves_into_the_guard() {
        let out = run("void f(s16 n) {\n    s16 i = 0;\n    s32 cnt = (u32) n << 16;\n    if (cnt) {\n        do { g(i); } while (++i != (cnt >> 16));\n    }\n}\n");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("if ((u32) n << 16) {\ns32 cnt = (u32) n << 16;"), "{}", out[0]);
    }

    #[test]
    fn assignment_form() {
        let out = run("void f(s16 n) {\n    s32 cnt;\n    cnt = (u32) n << 16;\n    if (cnt) {\n        g(cnt >> 16);\n    }\n}\n");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("if ((u32) n << 16) {\ncnt = (u32) n << 16;"), "{}", out[0]);
    }

    #[test]
    fn declines_a_local_read_after_the_block() {
        assert!(run("void f(s16 n) {\n    s32 cnt = n << 16;\n    if (cnt) {\n        g(cnt);\n    }\n    g(cnt);\n}\n").is_empty());
    }

    #[test]
    fn declines_side_effects() {
        assert!(run("void f(void) {\n    s32 v = h();\n    if (v) {\n        g(v);\n    }\n}\n").is_empty());
        assert!(run("void f(s32 *p) {\n    s32 v = *p++;\n    if (v) {\n        g(v);\n    }\n}\n").is_empty());
    }
}
