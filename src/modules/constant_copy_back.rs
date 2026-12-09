//! constant_copy_back: a local set once to a literal before a loop, copied into another local inside the loop
//! (`red = 0xA0; ... for (...) { ... d0 = red; ... }`), given the copy back right after it (`d0 = red; red = d0;`).
//! A run of such copies on consecutive lines gets its copies back together, after the run.
//!
//! The copy back changes nothing the program does: the local keeps its value. It changes what GCC 2.x makes of it.
//! A pseudo set once to a constant gets a REG_EQUIV note (local-alloc.c `update_equiv_regs`, `REG_N_SETS == 1`), and
//! reload then writes the constant at every use, so the local has no stack slot and its copies become `addiu sN,
//! $zero, K`. With a second set the note is never made: the local is an ordinary pseudo, spilled under pressure, and
//! its reads are byte loads from its slot. That is what a target shows with `sb $t0, 0x13c($sp)` after a constant
//! and later `lbu $sN, 0x13c($sp)` where the draft has the literal.
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64 -mno-check-zero-division`, a 570-instruction N64 ribbon effect that passes three
//! colour bytes, each set once to a literal before its two loops, to four vertex calls per segment): the target
//! stores the three bytes once (`sb` to 0x13C-0x13E) and loads them in the segment loop; the draft had them as
//! constants and no slots. Copying each back after the loop's copies took the function from 5325 to 4240 in
//! fast_judge, with the three slots and the target's callee-saved assignment for the copies (`$s4`-`$s6`). The other
//! way to give the local a second set, restating the literal at the end of the outer loop (loop_constant_restate),
//! made the slots too but scored 5710: it adds three stores the target does not have, while the copy back is deleted
//! by reload (the slot already holds the value), leaving only the target's dead `move $tN, $sM`. The account is read
//! from the dumps of that function (`.lreg`: no REG_EQUIV for the bytes once copied back), not a controlled test.
//!
//! Offered for each copy `d = x;` inside a braced loop body (or one of its blocks) after `x`'s set, innermost first,
//! when that set is `x`'s only assignment before the copy, `x` and `d` are both declared in the function, and `x` is
//! never stepped or has its address taken; one child per run of consecutive copies, at most eight.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "constant_copy_back",
    families: &["constant_copy_back"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "constant_copy_back";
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

/// Whether the mention at `at` is stepped (`++`, `--`) or has its address taken.
fn stepped_or_taken(text: &str, at: usize, len: usize) -> bool {
    let after = text[at + len..].trim_start();
    let before = text[..at].trim_end();
    after.starts_with("++")
        || after.starts_with("--")
        || before.ends_with("++")
        || before.ends_with("--")
        || (before.ends_with('&') && !before.ends_with("&&"))
}

/// Whether the mention at `at` is assigned (`x =`, `x +=`, ...), not compared.
fn assigned(text: &str, at: usize, len: usize) -> bool {
    let after = text[at + len..].trim_start();
    let mut chars = after.chars();
    match (chars.next(), chars.next()) {
        (Some('='), Some('=')) => false,
        (Some('='), _) => true,
        (Some(op), Some('=')) if "+-*/%&|^".contains(op) => true,
        (Some('<'), Some('<')) | (Some('>'), Some('>')) => after[2..].starts_with('='),
        _ => false,
    }
}

fn is_literal(t: &str) -> bool {
    let t = t.strip_prefix('-').unwrap_or(t).trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        let h = h.trim_end_matches(['u', 'U', 'l', 'L']);
        return !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit());
    }
    let d = t.trim_end_matches(['u', 'U', 'l', 'L', 'f', 'F']);
    !d.is_empty()
        && d.starts_with(|c: char| c.is_ascii_digit())
        && d.chars().all(|c| c.is_ascii_digit() || c == '.')
        && d.matches('.').count() <= 1
}

/// `a = b;` with two identifiers: (a, b).
fn simple_assign(line: &str) -> Option<(String, String)> {
    let body = line.trim().strip_suffix(';')?;
    let (lhs, rhs) = body.split_once('=')?;
    let (a, b) = (lhs.trim(), rhs.trim());
    (is_ident(a) && !rhs.starts_with('=') && !lhs.ends_with(['!', '<', '>', '+', '-', '*', '/', '%', '&', '|', '^']))
        .then(|| (a.to_string(), b.to_string()))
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

/// A declaration line: starts with a type word (not the name itself), has no call or assignment before the name.
fn declares(line: &str, at: usize) -> bool {
    let t = line.trim_start();
    let head = &line[..at];
    if head.trim().is_empty() {
        return false;
    }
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
    let declared = |x: &str| {
        mentions(&text, x).iter().any(|&p| {
            let Some(&(a, b)) = lines.iter().find(|&&(a, b)| a <= p && p < b) else { return false };
            p > open && declares(&text[a..b], p - a)
        })
    };
    // loop bodies as (brace, close)
    let bodies: Vec<(usize, usize)> = lines
        .iter()
        .filter(|&&(a, b)| a > open && loop_head(&text[a..b]))
        .filter_map(|&(a, b)| {
            let brace = a + text[a..b].rfind('{')?;
            Some((brace, matching_close(&text, brace)?))
        })
        .collect();
    // Is line `i` a copy `d = x;` of a constant local, inside a loop after x's one set? Gives (d, x, loop size).
    let copy = |i: usize| -> Option<(String, String, usize)> {
        let (ls, le) = lines[i];
        let (d, x) = simple_assign(&text[ls..le])?;
        if d == x || !is_ident(&x) || !declared(&d) || !declared(&x) {
            return None;
        }
        let all = mentions(&text, &x);
        if all.iter().any(|&p| p > open && stepped_or_taken(&text, p, x.len())) {
            return None;
        }
        let sets: Vec<usize> = all.iter().copied().filter(|&p| p > open && assigned(&text, p, x.len())).collect();
        let [set] = sets[..] else { return None };
        let (ss, se) = *lines.iter().find(|&&(a, b)| a <= set && set < b)?;
        let (_, k) = simple_assign(&text[ss..se]).or_else(|| {
            let body = text[ss..se].trim().strip_suffix(';')?;
            let (l, r) = body.split_once('=')?;
            Some((l.trim().to_string(), r.trim().to_string()))
        })?;
        if !is_literal(&k) || set >= ls {
            return None;
        }
        let size = bodies.iter().filter(|&&(b, c)| b > set && b < ls && ls < c).map(|&(b, c)| c - b).min()?;
        Some((d, x, size))
    };
    // (loop size, insertion offset, text) per child
    let mut kids: Vec<(usize, usize, String)> = vec![];
    let mut i = 0;
    while i < lines.len() {
        let Some(first) = copy(i) else {
            i += 1;
            continue;
        };
        let mut run = vec![first];
        let mut j = i + 1;
        while j < lines.len() {
            match copy(j) {
                Some(c) => run.push(c),
                None => break,
            }
            j += 1;
        }
        let (ls, le) = lines[i];
        let indent: String = text[ls..le].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let back: String = run.iter().map(|(d, x, _)| format!("{indent}{x} = {d};\n")).collect();
        let size = run.iter().map(|r| r.2).min().unwrap_or(0);
        kids.push((size, lines[j - 1].1, back));
        i = j;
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
        "constant_copy_back.variants" => {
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

    const SRC: &str = "void func(s32 n) {\n    u8 r, g, b;\n    u8 d0, d1, d2;\n    s32 i;\n    r = 0xA0;\n    g = 0x13;\n    b = 0xFF;\n    for (i = 0; i < n; i++) {\n        h(i);\n        d0 = r;\n        d1 = g;\n        d2 = b;\n        k(d0, d1, d2);\n    }\n}\n";

    #[test]
    fn copies_a_run_back_after_it() {
        let got = kids(SRC);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(
            got[0].contains("        d2 = b;\n        r = d0;\n        g = d1;\n        b = d2;\n        k(d0, d1, d2);\n"),
            "{}",
            got[0]
        );
    }

    #[test]
    fn left_alone() {
        // set twice, not a literal, stepped, address taken, copy outside any loop, copy target not a local
        let twice = SRC.replace("        h(i);\n", "        h(i);\n        r = 1;\n");
        assert!(kids(&twice).iter().all(|t| !t.contains("r = d0;")));
        assert!(kids(&SRC.replace("r = 0xA0;", "r = n;")).iter().all(|t| !t.contains("r = d0;")));
        assert!(kids(&SRC.replace("h(i);", "h(i); g++;")).iter().all(|t| !t.contains("g = d1;")));
        assert!(kids(&SRC.replace("h(i);", "h(&b);")).iter().all(|t| !t.contains("b = d2;")));
        let outside = "void func(void) {\n    u8 r, d;\n    r = 1;\n    d = r;\n    k(d);\n}\n";
        assert!(kids(outside).is_empty());
        assert!(kids(&SRC.replace("    u8 d0, d1, d2;\n", "    u8 d1, d2;\n")).iter().all(|t| !t.contains("r = d0;")));
    }
}
