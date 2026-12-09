//! loop_char_compare_local: a character literal a loop compares with (`while (... && (c != ']')) { if (... &&
//! (*f != ']')) ... }`), held in a local of its own set just before the loop, in a block around it
//! (`{ u8 close = ']'; while (... && (c != close)) { ... (*f != close) ... } }`).
//!
//! Both are one program. GCC 2.x's loop pass moves a literal's load out of the loop, then out of every loop around it
//! too when the outer loop is long enough (the move is judged by the register's lifetime, which after the first move
//! spans the whole inner loop); left at function level, the constant gets no register and is reloaded into a scratch
//! register at each use. A local set before the loop is used only inside it, so the outer loop finds its lifetime short
//! and leaves it where it is: the loop's preheader loads it once into a register of its own. Found matching a
//! 690-instruction N64 scanf worker (SN64 GCC 2.8.1 `-O2 -mfp64`): the scan-set parser's `']'` taken out of the
//! big format loop was reloaded at each compare and, with nothing between the loop's entry test and its top, jump2
//! cross-jumped the entry test into the loop (1175 -> 335 as a `u8` local, 605 as `s32`); the float reader's `'.'`
//! came out in `v0` instead of the reloaded `a3` (335 -> 120, `u8` and `s32` alike).
//!
//! For each loop (`while`/`for` with a braced body, `do { } while (...);`) and each character literal compared with
//! `==`/`!=` in it, but not in a loop inside it, when the loop is itself inside another loop: every such compare in the
//! loop takes the local, as a `u8` (every loop's first) and as an `s32`. Loops whose body has a `#` line, and literals already named by a
//! local, are left alone.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, close_paren, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_char_compare_local",
    families: &["loop_char_compare_local"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "loop_char_compare_local";
const LIMIT: usize = 24;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `(start, end)` of every loop statement in `clean[lo..hi]`: `while`/`for` with a braced body, `do { } while (...);`.
fn loops(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let head = re(r"(?<![\w.>])(?:do\s*\{|for\s*\(|while\s*\()");
    let brace = re(r"\s*\{");
    let tail = re(r"\s*while\s*\(");
    let semi = re(r"\s*;");
    let mut out = vec![];
    let mut tails: Vec<usize> = vec![];
    let mut at = lo;
    while let Some(m) = head.search_from(clean, at, false) {
        let start = m[0].unwrap();
        if start >= hi {
            break;
        }
        at = m[1].unwrap();
        if tails.contains(&start) {
            continue;
        }
        let open = m[1].unwrap() - 1;
        if clean[start] == 'd' {
            let Some(bclose) = close(clean, open, '{', '}') else { continue };
            let Some(t) = tail.match_at(clean, bclose) else { continue };
            let Some(cclose) = close_paren(clean, t[1].unwrap() - 1) else { continue };
            let Some(s) = semi.match_at(clean, cclose) else { continue };
            let w = clean[bclose..].iter().position(|&c| c == 'w').map(|p| bclose + p).unwrap();
            tails.push(w);
            out.push((start, s[1].unwrap()));
        } else {
            let Some(cclose) = close_paren(clean, open) else { continue };
            let Some(b) = brace.match_at(clean, cclose) else { continue };
            let Some(bclose) = close(clean, b[1].unwrap() - 1, '{', '}') else { continue };
            out.push((start, bclose));
        }
    }
    out.retain(|&(_, e)| e <= hi);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let all = loops(clean, lo, hi);
    // a compare of a character literal: the operator in clean text, the literal in the source
    let literal = re(r"'(?:\\.|[^'\\\n])'");
    let mut compares: Vec<(usize, usize, String)> = vec![];
    let mut at = lo;
    while let Some(m) = literal.search_from(source, at, false) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        if s >= hi {
            break;
        }
        at = e;
        if clean[s] != ' ' {
            continue;
        }
        let before = st(&clean[lo..s]);
        let after = st(&clean[e..hi]);
        let b = before.trim_end();
        let a = after.trim_start();
        if b.ends_with("==") || b.ends_with("!=") || a.starts_with("==") || a.starts_with("!=") {
            compares.push((s, e, st(&source[s..e])));
        }
    }
    // (loop start, loop end, literal, sites), in source order
    let mut found: Vec<(usize, usize, String, Vec<(usize, usize)>)> = vec![];
    for &(ls, le) in &all {
        // the constant only stays in the loop's preheader when there is an outer loop to keep it out of
        if st(&clean[ls..le]).contains('#') || !all.iter().any(|&(s, e)| s < ls && e >= le) {
            continue;
        }
        let inner: Vec<(usize, usize)> = all.iter().copied().filter(|&(s, e)| s > ls && e <= le).collect();
        let own = |s: usize, e: usize| s > ls && e <= le && !inner.iter().any(|&(is, ie)| s > is && e <= ie);
        for (_, _, lit) in compares.iter().filter(|(s, e, _)| own(*s, *e)) {
            if found.iter().any(|(fs, _, l, _)| *fs == ls && l == lit) {
                continue;
            }
            let sites = compares.iter().filter(|(s, e, l)| l == lit && own(*s, *e)).map(|&(s, e, _)| (s, e)).collect();
            found.push((ls, le, lit.clone(), sites));
        }
    }
    // every loop's `u8` local first, then the `s32` ones: the width matters less than which constant moves
    let mut out: Vec<(String, Text)> = vec![];
    for ty in ["u8", "s32"] {
        for (ls, le, lit, sites) in &found {
            let code = lit.chars().nth(1).unwrap() as u32;
            let local = format!("k{code:02X}");
            if re(&format!(r"\b{local}\b")).search(clean, 0).is_some() {
                continue;
            }
            let line = source[..*ls].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let indent: String = source[line..*ls].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
            let mut edits: Vec<(usize, usize, Text)> = vec![(*ls, *ls, cs(&format!("{{\n{indent}{ty} {local} = {lit};\n{indent}")))];
            edits.extend(sites.iter().map(|&(s, e)| (s, e, cs(&local))));
            edits.push((*le, *le, cs(&format!("\n{indent}}}"))));
            out.push((FAMILY.to_string(), edit(source, &edits)));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_char_compare_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_while_loop_takes_the_local_in_its_test_and_body() {
        let k = kids("s32 f(u8 *p, u8 *q) {\n    u8 c;\n\n    for (;;) {\n    while (((c = *(p++)) != 0) && (c != ']'))\n    {\n        if (*p != ']')\n        {\n            *(q++) = c;\n        }\n    }\n    if (g()) break;\n    }\n    return c;\n}\n");
        assert_eq!(k.len(), 2, "{k:?}");
        assert!(
            k[0].contains("    {\n    u8 k5D = ']';\n    while (((c = *(p++)) != 0) && (c != k5D))\n    {\n        if (*p != k5D)\n        {\n            *(q++) = c;\n        }\n    }\n    }\n    if (g()) break;"),
            "{}",
            k[0]
        );
        assert!(k[1].contains("s32 k5D = ']';"), "{}", k[1]);
    }

    #[test]
    fn a_do_loop_and_each_literal_once() {
        let k = kids("s32 f(u8 *p) {\n    s32 c;\n    s32 n;\n\n    n = 0;\n    while (*p) {\n    c = *p;\n    do\n    {\n        if (c == '.') n++;\n        if ('e' == c) n += 2;\n        c = *(++p);\n    } while ((c != '.') && (c != 0));\n    }\n    return n;\n}\n");
        assert_eq!(k.len(), 4, "{k:?}");
        assert!(k[0].contains("    {\n    u8 k2E = '.';\n    do\n") && k[0].contains("if (c == k2E) n++;") && k[0].contains("} while ((c != k2E) && (c != 0));\n    }\n    }\n    return n;"), "{}", k[0]);
        assert!(k[1].contains("u8 k65 = 'e';") && k[1].contains("if (k65 == c) n += 2;") && k[1].contains("if (c == '.')"), "{}", k[1]);
        assert!(k[2].contains("s32 k2E = '.';") && k[3].contains("s32 k65 = 'e';"), "{k:?}");
    }

    #[test]
    fn only_the_innermost_loop_and_only_compares() {
        // the literal compared in the inner loop goes to the inner loop alone; a stored literal is no compare
        let k = kids("void f(u8 *p, u8 *q) {\n    while (*p) {\n        while (*p != ',') {\n            p++;\n        }\n        *q = ',';\n        p++;\n    }\n}\n");
        assert_eq!(k.len(), 2, "{k:?}");
        assert!(k[0].contains("        {\n        u8 k2C = ',';\n        while (*p != k2C) {\n            p++;\n        }\n        }\n        *q = ',';"), "{}", k[0]);
        assert!(kids("void f(u8 *p) {\n    while (*p) {\n        *p = ',';\n        p++;\n    }\n}\n").is_empty());
        // a loop in no other loop
        assert!(kids("void f(u8 *p) {\n    while (*p != ',') {\n        p++;\n    }\n}\n").is_empty());
        // a comment's quote is no literal
        assert!(kids("void f(u8 *p) {\n    while (*p) {\n        /* == ',' */\n        p++;\n    }\n}\n").is_empty());
    }
}
