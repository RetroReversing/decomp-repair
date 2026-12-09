//! loop_constant_restate: a local set once to a literal before a loop and only read after that (`blue = 0xFF;
//! ... for (...) { ... (blue << 8) ... }`), set to the same literal again as the loop body's last statement.
//!
//! The value never changes, so the restatement changes nothing the program does. It changes what GCC 2.x's loop pass
//! may do: with the local set inside the loop after its reads, `loop_reg_used_before_p` keeps that set where it is,
//! the local is no longer invariant in the loop, and nothing computed from it (`zero_extend`, the shift) is hoisted.
//! The reads then stay in the body as the target has them, and the value keeps a register of its own instead of being
//! folded into a hoisted constant.
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64 -mno-check-zero-division`, a 612-instruction N64 ribbon effect that packs
//! `(red << 24) + (green << 16) + (blue << 8) + alpha` for four vertices per segment): the target recomputes
//! `andi $v0, $fp, 0xff; sll $v0, $v0, 8` inside its colour loop, while the draft's loop pass hoisted the shifted
//! `blue` to the preheader and cse/reload folded it to `ori 0xff00`. Restating `blue = 0xFF;` at the end of the colour
//! loop took the function from 7229 to 6878 in fast_judge; at the end of the enclosing loop instead 6958, at both
//! 7252, and as the first statement of either loop nothing (loop.c moves a set that comes before every read). The
//! loop.c account is read from the dumps of that function (gcc-2.8.1 loop.c `scan_loop`, the `REG_USERVAR_P` /
//! `loop_reg_used_before_p` test), not from a controlled test.
//!
//! Offered for each loop with a braced body after the set whose body reads the local, innermost loops first, when the
//! set is the local's only assignment, every other mention only reads it (no step, no address taken), and the local
//! is declared in the function.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_constant_restate",
    families: &["loop_constant_restate"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_constant_restate";
const LIMIT: usize = 8;

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.starts_with(|c: char| c.is_ascii_digit()) && t.chars().all(is_word)
}

/// Byte offsets of `word` in `text` at word boundaries, not as a member (`.word`, `->word`).
fn mentions(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    text.match_indices(word)
        .map(|(s, _)| s)
        .filter(|&s| {
            let e = s + word.len();
            (s == 0 || !(is_word(b[s - 1] as char) || b[s - 1] == b'.' || (b[s - 1] == b'>' && s >= 2 && b[s - 2] == b'-')))
                && (e >= b.len() || !is_word(b[e] as char))
        })
        .collect()
}

/// Whether the mention of a `len`-byte name at `at` only reads it (no assignment, step or address taken).
fn is_read(text: &str, at: usize, len: usize) -> bool {
    let after = text[at + len..].trim_start();
    let before = text[..at].trim_end();
    if after.starts_with("++") || after.starts_with("--") || before.ends_with("++") || before.ends_with("--") {
        return false;
    }
    if before.ends_with('&') && !before.ends_with("&&") {
        return false;
    }
    let mut chars = after.chars();
    match (chars.next(), chars.next()) {
        (Some('='), Some('=')) => true,
        (Some('='), _) => false,
        (Some(op), Some('=')) if "+-*/%&|^".contains(op) => false,
        (Some('<'), Some('<')) | (Some('>'), Some('>')) => !after[2..].starts_with('='),
        _ => true,
    }
}

fn is_literal(t: &str) -> bool {
    let t = t.strip_prefix('-').unwrap_or(t).trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        let h = h.trim_end_matches(['u', 'U', 'l', 'L']);
        return !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit());
    }
    let d = t.trim_end_matches(['u', 'U', 'l', 'L', 'f', 'F']);
    !d.is_empty() && d.starts_with(|c: char| c.is_ascii_digit()) && d.chars().all(|c| c.is_ascii_digit() || c == '.')
        && d.matches('.').count() <= 1
}

/// `x = K;` with a literal `K`: (x, K).
fn constant_set(line: &str) -> Option<(String, String)> {
    let body = line.trim().strip_suffix(';')?;
    let (lhs, rhs) = body.split_once('=')?;
    let (x, k) = (lhs.trim(), rhs.trim());
    (is_ident(x) && !rhs.starts_with('=') && is_literal(k)).then(|| (x.to_string(), k.to_string()))
}

fn loop_head(line: &str) -> bool {
    let t = line.trim();
    (t.starts_with("for (") || t.starts_with("for(") || t.starts_with("while (") || t.starts_with("while(") || t == "do {")
        && t.ends_with('{')
}

fn matching_close(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, c) in text[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + i);
                }
            }
            _ => {}
        }
    }
    None
}

/// A declaration line: starts with a type word, has no call or assignment before the name.
fn declares(line: &str, at: usize) -> bool {
    let t = line.trim_start();
    let head = &line[..at];
    let first: String = t.chars().take_while(|&c| is_word(c)).collect();
    !first.is_empty()
        && !["return", "if", "for", "while", "do", "switch", "case", "goto", "else"].contains(&first.as_str())
        && !head.contains('(')
        && !head.contains('=')
        && line.trim_end().ends_with(';')
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let e = e.min(source.len());
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e].iter().collect();
    let post: String = source[e..].iter().collect();
    let Some(open) = text.find('{') else { return vec![] };
    let mut lines: Vec<(usize, usize)> = vec![];
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        lines.push((at, at + line.len()));
        at += line.len();
    }
    // (body length, insertion offset, text) per child
    let mut kids: Vec<(usize, usize, String)> = vec![];
    for &(ls, le) in &lines {
        if ls < open {
            continue;
        }
        let Some((x, k)) = constant_set(&text[ls..le]) else { continue };
        let all = mentions(&text, &x);
        let set_at = ls + text[ls..le].find(x.as_str()).unwrap_or(0);
        let line_of = |p: usize| lines.iter().find(|&&(a, b)| a <= p && p < b).copied().unwrap_or((p, p));
        let declared = all.iter().any(|&p| {
            let (a, b) = line_of(p);
            p > open && p < set_at && declares(&text[a..b], p - a)
        });
        let only_reads = all.iter().all(|&p| p == set_at || p < open || is_read(&text, p, x.len()));
        if !declared || !only_reads {
            continue;
        }
        for &(hs, he) in lines.iter().filter(|&&(a, _)| a > ls) {
            if !loop_head(&text[hs..he]) {
                continue;
            }
            let brace = hs + text[hs..he].rfind('{').unwrap();
            let Some(close) = matching_close(&text, brace) else { continue };
            if !all.iter().any(|&p| p > brace && p < close) {
                continue;
            }
            let (cs_, _) = line_of(close);
            if !text[cs_..close].trim().is_empty() {
                continue;
            }
            let indent = &text[cs_..close];
            kids.push((close - brace, cs_, format!("{indent}    {x} = {k};\n")));
        }
    }
    kids.sort_by_key(|(len, at, _)| (*len, *at));
    let mut out: Vec<(String, Vec<char>)> = vec![];
    for (_, at, line) in kids.into_iter().take(LIMIT) {
        let child = cs(&format!("{pre}{}{line}{}{post}", &text[..at], &text[at..]));
        if child != source && !out.iter().any(|(_, t)| *t == child) {
            out.push((FAMILY.to_string(), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_constant_restate.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "void func(u32 *out, s32 n, s32 m) {\n    u8 blue, alpha;\n    s32 i, j;\n    blue = 0xFF;\n    alpha = 0;\n    for (i = 0; i < n; i++) {\n        g(i);\n        for (j = 0; j < m; j++) {\n            out[j] = (blue << 8) + alpha;\n            alpha -= 3;\n        }\n    }\n}\n";

    #[test]
    fn restates_the_constant_at_the_end_of_each_loop_innermost_first() {
        let got = kids(SRC);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got[0].contains("            alpha -= 3;\n            blue = 0xFF;\n        }\n    }\n"), "{}", got[0]);
        assert!(got[1].contains("            alpha -= 3;\n        }\n        blue = 0xFF;\n    }\n"), "{}", got[1]);
    }

    #[test]
    fn left_alone() {
        // set twice, stepped, address taken, not read in any loop, a global
        let twice = SRC.replace("    alpha = 0;\n", "    alpha = 0;\n    blue = 1;\n");
        assert!(kids(&twice).iter().all(|t| !t.contains("blue = 0xFF;\n        }")));
        assert!(kids(&SRC.replace("alpha -= 3;", "alpha -= 3; blue++;")).is_empty());
        assert!(kids(&SRC.replace("g(i);", "g(&blue);")).is_empty());
        assert!(kids(&SRC.replace("(blue << 8) + alpha", "alpha")).is_empty());
        assert!(kids(&SRC.replace("    u8 blue, alpha;\n", "    u8 alpha;\n")).is_empty());
        // alpha is stepped in the loop, so it never gets a child
        assert!(kids(SRC).iter().all(|t| !t.contains("alpha = 0;\n        }")));
    }
}
