//! Rust-only repair: a bit test on a signed narrow member read through an `s32` local, where the target loads the
//! member signed (`lh`/`lb`) right before the `andi`.
//!
//! ```text
//! if (q->m1C & 2) {                      s32 bit_test0;
//!     ...                           ->   ...
//! }                                      bit_test0 = q->m1C;
//!                                        if (bit_test0 & 2) {
//! ```
//!
//! An `s16` member tested as `if (q->m1C & 2)` compiles to `lhu; andi` (SN GCC 2.8.1): only the low bits are read,
//! so the sign extension becomes a zero extension. The target's `lh $v0, 0x1c($v1); andi $v0, $v0, 2` came back once
//! the member was read into an `s32` local first (a 551-instruction N64 state function, the last opcode row, 1875 ->
//! 1675). That the user variable is what keeps the signed load is an observation, not read in combine.c (SN's build
//! has no public source). Casts (`(s32) q->m1C & 2`), a `u16` cast, `!= 0` and bit-field members all kept `lhu`.
//!
//! The children are gated on the assembly: a `lh`/`lb` whose register an `andi` with the test's mask reads within the
//! next three instructions. Each `if (EXPR & K)` (also `(EXPR & K) != 0` and `!(EXPR & K)`) whose `EXPR` is not a
//! plain name gets a child of its own, and one child stages them all. The local is declared at the top of the body and
//! assigned just before the `if`; an `if` that is an `else`'s or another statement's body is left alone.
use super::aero_text::{match_close, text, trim_span};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "signed_bit_test_local",
    families: &["signed_bit_test_local"],
    needs: &["source", "name", "asm"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "signed_bit_test_local";
const LOCAL: &str = "bit_test";

fn number(s: &str) -> Option<i64> {
    let s = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    let (neg, s) = s.strip_prefix('-').map_or((false, s), |r| (true, r));
    let v = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else {
        s.parse().ok()?
    };
    Some(if neg { -v } else { v })
}

/// Instructions of the assembly, one per line, without `/* ... */` address comments, labels and directives.
fn instructions(asm: &[char]) -> Vec<Vec<String>> {
    let mut out = vec![];
    for line in asm.iter().collect::<String>().lines() {
        let mut l = line.trim();
        while l.starts_with("/*") {
            match l.find("*/") {
                Some(p) => l = l[p + 2..].trim(),
                None => break,
            }
        }
        if l.is_empty() || l.starts_with('.') || l.ends_with(':') || l.starts_with("glabel") || l.starts_with("endlabel") {
            continue;
        }
        let mut parts = l.splitn(2, char::is_whitespace);
        let op = parts.next().unwrap_or("").to_string();
        let mut words = vec![op];
        words.extend(parts.next().unwrap_or("").split(',').map(|a| a.trim().to_string()));
        out.push(words);
    }
    out
}

/// The masks an `andi` applies to the register a signed narrow load (`lh`/`lb`) just set.
fn signed_masks(asm: &[char]) -> Vec<i64> {
    let ins = instructions(asm);
    let mut masks = vec![];
    for (i, w) in ins.iter().enumerate() {
        if !(w[0] == "lh" || w[0] == "lb") || w.len() < 2 {
            continue;
        }
        let reg = &w[1];
        for next in ins.iter().skip(i + 1).take(3) {
            if next[0] == "andi" && next.len() == 4 && &next[2] == reg {
                if let Some(k) = number(&next[3]) {
                    if !masks.contains(&k) {
                        masks.push(k);
                    }
                }
                break;
            }
            if next.get(1) == Some(reg) {
                break;
            }
        }
    }
    masks
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let masks = signed_masks(asm);
    if masks.is_empty() {
        return vec![];
    }
    let clean = &part.clean;
    // `if (`, its condition: `EXPR & K`, `(EXPR & K) != 0` or `!(EXPR & K)`
    let test = re(r"^\s*(?:!\s*\(\s*)?\(?\s*(.+?)\s*&\s*(0[xX][0-9A-Fa-f]+|\d+)[uUlL]*\s*\)?\s*(?:!=\s*0\s*)?\)?\s*$");
    let plain = re(r"^\s*[A-Za-z_]\w*\s*$");
    let mut sites: Vec<(usize, (usize, usize), String)> = vec![];
    for m in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let open = m[1].unwrap() - 1;
        let Some(close) = match_close(clean, open) else { continue };
        let cond: Vec<char> = clean[open + 1..close].to_vec();
        let Some(t) = test.match_at(&cond, 0) else { continue };
        let (ea, eb) = (t[2].unwrap(), t[3].unwrap());
        let expr = text(&cond, ea, eb);
        if plain.match_at(&cs(&expr), 0).is_some() || expr.contains('&') || expr.contains('|') || expr.contains('=') {
            continue;
        }
        if !(expr.contains("->") || expr.contains('.') || expr.contains('[') || expr.trim_start().starts_with('*')) {
            continue;
        }
        let Some(k) = number(&text(&cond, t[4].unwrap(), t[5].unwrap())) else { continue };
        if !masks.contains(&k) {
            continue;
        }
        // balanced parentheses in the read itself
        let depth = expr.chars().fold(0i32, |d, c| d + (c == '(') as i32 - (c == ')') as i32);
        if depth != 0 {
            continue;
        }
        // the `if` must start a statement of its own: after `;`, `{`, `}` or a label's `:`, not after `else`
        let start = m[0].unwrap();
        let before: String = clean[part.opening..start].iter().collect();
        let prev = before.trim_end();
        if !(prev.ends_with(';') || prev.ends_with('{') || prev.ends_with('}') || prev.ends_with(':')) {
            continue;
        }
        let (sa, sb) = trim_span(clean, open + 1 + ea, open + 1 + eb);
        sites.push((start, (sa, sb), text(&part.source, sa, sb)));
    }
    if sites.is_empty() {
        return vec![];
    }
    let mut used = 0;
    while finditer(&re(&format!(r"\b{LOCAL}{used}\b")), clean, 0, clean.len()).first().is_some() {
        used += 1;
    }
    let child = |chosen: &[usize]| {
        let mut edits = vec![];
        let mut decls = String::new();
        for (n, &i) in chosen.iter().enumerate() {
            let local = format!("{LOCAL}{}", used + n);
            decls.push_str(&format!("\n    s32 {local};"));
            let (start, (sa, sb), expr) = &sites[i];
            edits.push((*start, *start, cs(&format!("{local} = {expr};\n{}", indent(&part.source, *start)))));
            edits.push((*sa, *sb, cs(&local)));
        }
        edits.push((part.opening + 1, part.opening + 1, cs(&decls)));
        edit(source, &edits)
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> = (0..sites.len()).map(|i| (cs(FAMILY), child(&[i]))).collect();
    if sites.len() > 1 {
        let all: Vec<usize> = (0..sites.len()).collect();
        out.push((cs(FAMILY), child(&all)));
    }
    out
}

/// The indentation of the line holding `at`.
fn indent(source: &[char], at: usize) -> String {
    let mut s = at;
    while s > 0 && source[s - 1] != '\n' {
        s -= 1;
    }
    source[s..at].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "signed_bit_test_local.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]), &text_of(a.get(2).copied().unwrap_or("")));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).iter().map(|v| v.1.iter().collect()).collect()
    }

    const SRC: &str = "typedef struct { char pad[0x1C]; s16 m1C; } Ctl;\nvoid g(void);\nvoid f(Ctl *q) {\n    if (q->m1C & 2) {\n        g();\n    }\n}\n";
    const ASM: &str = "glabel f\n/* 0 0 */ lh $v0, 0x1C($a0)\n/* 4 4 */ andi $v0, $v0, 0x2\n/* 8 8 */ beqz $v0, .L1\n";

    #[test]
    fn member_bit_test_is_read_through_a_word_local() {
        let v = all(SRC, ASM);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("void f(Ctl *q) {\n    s32 bit_test0;"), "{}", v[0]);
        assert!(v[0].contains("    bit_test0 = q->m1C;\n    if (bit_test0 & 2) {"), "{}", v[0]);
    }

    #[test]
    fn nothing_without_a_signed_load_feeding_the_mask() {
        assert!(all(SRC, &ASM.replace("lh ", "lhu ")).is_empty());
        assert!(all(SRC, &ASM.replace("0x2", "0x4")).is_empty());
    }

    #[test]
    fn else_if_and_plain_names_are_left_alone() {
        let src = "void g(void);\nvoid f(s16 *p, s16 x) {\n    if (x) g(); else if (p[1] & 2) g();\n    if (x & 2) g();\n}\n";
        assert!(all(src, ASM).is_empty());
    }

    #[test]
    fn negated_and_compared_tests_and_one_child_for_all() {
        let src = "typedef struct { s16 a; s16 b; } S;\nvoid g(void);\nvoid f(S *p) {\n    if (!(p->a & 2)) {\n        return;\n    }\n    if ((p->b & 2) != 0) g();\n}\n";
        let v = all(src, ASM);
        assert_eq!(v.len(), 3, "{v:?}");
        assert!(v[0].contains("bit_test0 = p->a;\n    if (!(bit_test0 & 2))"), "{}", v[0]);
        assert!(v[2].contains("s32 bit_test0;\n    s32 bit_test1;") && v[2].contains("if ((bit_test1 & 2) != 0)"), "{}", v[2]);
    }
}
