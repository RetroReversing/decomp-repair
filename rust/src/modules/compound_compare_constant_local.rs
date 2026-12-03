//! Rust-only repair: the constant of one `v == K` term inside a compound `if` condition, set in a local before the `if`.
//!
//! `k_ = 1; if (((type == 0x1A0) && (flag == k_)) || (type == 0x3FC) || ...) { ... }` is the same program as the
//! literal. Set in a statement of its own before the condition, the `1` is a pseudo that lives across the first
//! branch of the `&&`, so global allocation gives it a register of its own (`$a0`) and reorg can put its `li` in
//! that branch's delay slot; written as the literal, the `1` is born after the branch, local allocation takes
//! `$v0`/`$v1` for it and the byte it is compared with, and the compared word loses `$v1`. In a 3,000-instruction
//! N64 display-list builder (SN GCC 2.8.1 `-O2 -mfp32`), a 19-term `||` chain headed by `(t == 0x1A0 && b == 1)`
//! needed it: 740 -> 275. (Why the register moves: read from the allocation dumps, not checked in the compiler
//! source.) `constant_condition_local` covers a plain `if (v == K)` chain head; this covers a term inside `&&`/`||`.
//!
//! One child per `== K` term (K a decimal of at most three digits, followed by `)`) of an `if` whose condition holds
//! `&&` or `||` and that does not follow `else`: `NAME = K;` on its own line before the `if`, the term reading
//! `NAME`, `s32 NAME;` declared at the top of the function. Conditions with more `==` terms come first.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "compound_compare_constant_local",
    families: &["compound_compare_constant_local"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "compound_compare_constant_local";
const LIMIT: usize = 32;
const PER_IF: usize = 3;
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

/// One past the parenthesis matching the `(` at `i`.
fn close(t: &[char], i: usize, end: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (k, c) in t.iter().enumerate().take(end).skip(i) {
        if *c == '(' {
            depth += 1;
        } else if *c == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

/// The positions (in `t`) of every `K` of a `== K)` term between `lo` and `hi`.
fn constant_terms(t: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut i = lo;
    while i + 1 < hi {
        if t[i] == '=' && t[i + 1] == '=' && (i == 0 || !matches!(t[i - 1], '=' | '!' | '<' | '>')) {
            let a = skip_ws(t, i + 2, hi);
            let mut b = a;
            while b < hi && t[b].is_ascii_digit() {
                b += 1;
            }
            let after = skip_ws(t, b, hi);
            if b > a && b - a <= 3 && t.get(after) == Some(&')') && (b == a + 1 || t[a] != '0') {
                out.push((a, b));
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    let local = (0..).map(|n| if n == 0 { "kc_".to_string() } else { format!("kc{n}_") }).find(|w| {
        let w: Vec<char> = w.chars().collect();
        !(0..t.len()).any(|i| i + w.len() <= t.len() && t[i..i + w.len()] == *w && (i == 0 || !ident_char(t[i - 1])))
    });
    let Some(local) = local else { return vec![] };
    let mut found: Vec<(usize, usize, Text)> = vec![];
    for i in top..end {
        if !word_at(t, i, "if") {
            continue;
        }
        let mut b = i;
        while b > top && t[b - 1].is_whitespace() {
            b -= 1;
        }
        if b >= 4 && s(&t[b - 4..b]) == "else" {
            continue;
        }
        // The `if` starts its own line (the local's statement goes on the line before it).
        let line = (top..i).rev().find(|&k| t[k] == '\n').map(|k| k + 1).unwrap_or(i);
        if t[line..i].iter().any(|c| !c.is_whitespace()) {
            continue;
        }
        let p = skip_ws(t, i + 2, end);
        if t.get(p) != Some(&'(') {
            continue;
        }
        let Some(pc) = close(t, p, end) else { continue };
        let cond = s(&t[p + 1..pc - 1]);
        if !cond.contains("&&") && !cond.contains("||") {
            continue;
        }
        let terms = cond.matches("==").count();
        let indent: String = t[line..i].iter().collect();
        for (a, b) in constant_terms(t, p + 1, pc - 1).into_iter().take(PER_IF) {
            let k = s(&t[a..b]);
            let edits = vec![
                (top, top, cs(&format!("\n    s32 {local};"))),
                (i, i, cs(&format!("{local} = {k};\n{indent}"))),
                (a, b, cs(&local)),
            ];
            found.push((terms, a, edit(source, &edits)));
        }
    }
    found.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(&y.1)));
    found.into_iter().take(LIMIT).map(|(_, _, child)| (cs(FAMILY), child)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compound_compare_constant_local.variants" => {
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
    fn sets_an_inner_terms_constant_in_a_local() {
        let src = "void f(s32 *p) {\n    s32 t;\n    t = p[0];\n    if (((t == 0x1A0) && (p[1] == 1)) || (t == 0x3FC) || (t == 0x139)) {\n        x = 1;\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        assert_eq!(
            s(&res[0].1),
            "void f(s32 *p) {\n    s32 kc_;\n    s32 t;\n    t = p[0];\n    kc_ = 1;\n    if (((t == 0x1A0) && (p[1] == kc_)) || (t == 0x3FC) || (t == 0x139)) {\n        x = 1;\n    }\n}\n"
        );
    }

    #[test]
    fn leaves_simple_and_else_tests() {
        let src = "void f(void) {\n    if (a == 1) { x = 1; }\n    if (a) { x = 2; } else if ((a == 2) || (b == 3)) { x = 3; }\n    if ((a != 1) && (b >= 2)) { x = 4; }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty(), "{:?}", variants(&cs(src), &cs("f")));
    }
}
