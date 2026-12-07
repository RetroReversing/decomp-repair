//! A countdown loop written `while (n--)` (or `while (n-- != 0)`) spelled as the equivalent
//! `while (--n != -1)`, and back.
//!
//! Both test the old value against zero and leave `n` at -1, but GCC 2.7.2 builds them differently:
//! the post-decrement keeps the old value in a copy (`move $v0, $s0; bnez $v0; addiu $s0, -1`),
//! the pre-decrement compares the counter itself with a -1 held in a register
//! (`addiu $s0, -1; li $v0, -1; beq $s0, $v0` before the loop, `bne $s0, $s1` at its end).
//! A printf-style formatter (808 instructions, KMC GCC 2.7.2 -O1) copied its digits with the
//! pre-decrement form: the post-decrement cost 1510 and the spelling was the last edit before the
//! match. The library had rewrites around `!= -1` do-while loops, but none that changed a
//! `while` condition between the two spellings.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "postdec_loop_sentinel",
    families: &["postdec_loop_sentinel"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "postdec_loop_sentinel";
const LIMIT: usize = 8;

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The identifier at `chars[i..]`, if one starts there.
fn ident_at(chars: &[char], i: usize) -> Option<usize> {
    if i >= chars.len() || !is_ident_start(chars[i]) {
        return None;
    }
    let mut j = i;
    while j < chars.len() && is_ident(chars[j]) {
        j += 1;
    }
    Some(j)
}

fn skip_ws(chars: &[char], mut i: usize) -> usize {
    while i < chars.len() && (chars[i] == ' ' || chars[i] == '\t') {
        i += 1;
    }
    i
}

fn starts(chars: &[char], i: usize, s: &str) -> bool {
    let s: Vec<char> = s.chars().collect();
    i + s.len() <= chars.len() && chars[i..i + s.len()] == s[..]
}

/// The condition of a `while (` at `open` (the index just past the parenthesis): the rewritten
/// condition text and the index of its closing parenthesis.
fn rewrite_condition(chars: &[char], open: usize) -> Option<(String, usize)> {
    let i = skip_ws(chars, open);
    // `--n != -1` -> `n--`
    if starts(chars, i, "--") {
        let id = skip_ws(chars, i + 2);
        let end = ident_at(chars, id)?;
        let name: String = chars[id..end].iter().collect();
        let mut k = skip_ws(chars, end);
        if !starts(chars, k, "!=") {
            return None;
        }
        k = skip_ws(chars, k + 2);
        if !starts(chars, k, "-1") || chars.get(k + 2).is_some_and(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        k = skip_ws(chars, k + 2);
        if chars.get(k) != Some(&')') {
            return None;
        }
        return Some((format!("{name}--"), k));
    }
    // `n--` or `n-- != 0` -> `--n != -1`
    let end = ident_at(chars, i)?;
    let name: String = chars[i..end].iter().collect();
    let mut k = skip_ws(chars, end);
    if !starts(chars, k, "--") {
        return None;
    }
    k = skip_ws(chars, k + 2);
    if starts(chars, k, "!=") {
        k = skip_ws(chars, k + 2);
        if chars.get(k) != Some(&'0') || chars.get(k + 1).is_some_and(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        k = skip_ws(chars, k + 1);
    }
    if chars.get(k) != Some(&')') {
        return None;
    }
    Some((format!("--{name} != -1"), k))
}

/// One child per `while` condition that has the other spelling, each changing only that loop.
pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < source.len() && out.len() < LIMIT {
        if starts(source, i, "while") && (i == 0 || !is_ident(source[i - 1])) {
            let p = skip_ws(source, i + 5);
            if source.get(p) == Some(&'(') {
                if let Some((cond, close)) = rewrite_condition(source, p + 1) {
                    let mut next: Vec<char> = source[..p + 1].to_vec();
                    next.extend(cond.chars());
                    next.extend_from_slice(&source[close..]);
                    out.push((cs(FAMILY), next));
                }
            }
            i += 5;
            continue;
        }
        i += 1;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "postdec_loop_sentinel.variants" => {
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
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn post_decrement_becomes_sentinel_compare() {
        let out = run("void f(s32 n, char *s) {\n    while (n-- != 0) {\n        put(*s++);\n    }\n}\n");
        assert_eq!(out, vec!["void f(s32 n, char *s) {\n    while (--n != -1) {\n        put(*s++);\n    }\n}\n"]);
        let out = run("void f(s32 n) {\n    while (n--) {\n        g();\n    }\n}\n");
        assert_eq!(out, vec!["void f(s32 n) {\n    while (--n != -1) {\n        g();\n    }\n}\n"]);
    }

    #[test]
    fn sentinel_compare_becomes_post_decrement() {
        let out = run("void f(s32 len) {\n    do {\n        g();\n    } while (--len != -1);\n}\n");
        assert_eq!(out, vec!["void f(s32 len) {\n    do {\n        g();\n    } while (len--);\n}\n"]);
    }

    #[test]
    fn one_child_per_loop() {
        let out = run("void f(s32 a, s32 b) {\n    while (a--) g();\n    while (b-- != 0) h();\n}\n");
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("while (--a != -1) g();\n    while (b-- != 0) h();"));
        assert!(out[1].contains("while (a--) g();\n    while (--b != -1) h();"));
    }

    #[test]
    fn leaves_other_conditions_alone() {
        assert!(run("void f(s32 n) {\n    while (n-- > 0) g();\n    while (--n != -10) g();\n    while (n-- != 0x10) g();\n    while (p->n--) g();\n    dowhile (n--);\n}\n").is_empty());
    }

    #[test]
    fn dispatch_answers_its_name() {
        assert!(dispatch("postdec_loop_sentinel.variants", &["void f(s32 n) { while (n--) g(); }", "f"]).is_some());
        assert!(dispatch("other.variants", &["", ""]).is_none());
    }
}
