//! do_while_post_step_for: m2c's counted `do { ...; *p++ = v; } while (++i < N);` written with the counter stepped
//! before the pointer, as the `for (i = 0; i < N; i++, p++) { ...; *p = v; }` it came from, and as the same do-while
//! with both steps in its test (`} while (++i, p++, i < N);`).
//!
//! m2c puts the pointer's step where the store reads it and the counter's in the test, so the C steps the pointer
//! first. IDO 5.3 at `-O1` reloads each stack variable for its step in the order the steps are written, and hands out
//! temporaries in rotation: a 152-instruction N64 IDO `-O1` texture builder loaded the counter into `$t6`/`$t7` and the
//! pointer into `$t8`/`$t9` where m2c's order gave the reverse (seven register rows, 185 -> 0 with either child). Each
//! single step the library had (splitting the store's `p++` off, moving a body step into a `for` header) left the order
//! as it was or worse, and no family turned the counted do-while into its `for`.
//!
//! The `for` child is offered only when the counter is set to a literal at most a few statements before the `do` (in
//! the same block, those statements not naming it) and the bound is a literal the first value satisfies, so the
//! `for`'s first test is the do-while's always-true one. A body with `continue` is left alone (it would skip the
//! store's step in the do-while but not in the `for`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "do_while_post_step_for",
    families: &["do_while_post_step_for", "do_while_post_step_comma"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FOR_FAMILY: &str = "do_while_post_step_for";
const COMMA_FAMILY: &str = "do_while_post_step_comma";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn closing(text: &[char], open: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in text.iter().enumerate().skip(open) {
        if c == left {
            depth += 1;
        } else if c == right {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

fn names(text: &str, var: &str) -> bool {
    re(&format!(r"\b{var}\b")).search(&cs(text), 0).is_some()
}

/// An integer literal's value (`16`, `0x10`, `-1`, `16U`).
fn literal(text: &str) -> Option<i64> {
    let t = text.trim().trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
    let (neg, t) = match t.strip_prefix('-') {
        Some(rest) => (true, rest.trim()),
        None => (false, t),
    };
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else {
        t.parse::<i64>().ok()?
    };
    Some(if neg { -v } else { v })
}

fn holds(a: i64, rel: &str, b: i64) -> bool {
    match rel {
        "<" => a < b,
        "<=" => a <= b,
        ">" => a > b,
        ">=" => a >= b,
        "!=" => a != b,
        _ => false,
    }
}

/// The start of the line `a` is on when only whitespace precedes it there and only whitespace follows `b` up to the
/// newline (so the statement can go with its line), else `(a, b)` itself.
fn cut(clean: &[char], a: usize, b: usize) -> (usize, usize) {
    let ls = clean[..a].iter().rposition(|&c| c == '\n').map_or(a, |p| p + 1);
    let le = clean[b..].iter().position(|&c| c == '\n').map_or(b, |p| b + p + 1);
    if clean[ls..a].iter().all(|c| c.is_whitespace()) && clean[b..le].iter().all(|c| c.is_whitespace()) {
        (ls, le)
    } else {
        (a, b)
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let mut out: Vec<(String, Text)> = vec![];
    let test = re(&format!(r"^\+\+\s*({IDENT})\s*(<=|>=|<|>|!=)\s*([^=;{{}},]+)$"));
    let store = re(&format!(r"^\*\s*({IDENT})\s*\+\+\s*=(?:[^=])"));
    let bare = re(&format!(r"^({IDENT})\s*\+\+$"));
    for m in re(r"\bdo\s*\{").find_all(&clean[lo..hi]) {
        let at = lo + m[0].unwrap();
        let brace = lo + m[1].unwrap() - 1;
        let Some(end) = closing(clean, brace, '{', '}') else { continue };
        // `} while (COND);`
        let mut k = end + 1;
        while k < hi && clean[k].is_whitespace() {
            k += 1;
        }
        if st(&clean[k..(k + 5).min(hi)]) != "while" {
            continue;
        }
        k += 5;
        while k < hi && clean[k].is_whitespace() {
            k += 1;
        }
        if k >= hi || clean[k] != '(' {
            continue;
        }
        let cond_open = k;
        let Some(cond_close) = closing(clean, cond_open, '(', ')') else { continue };
        let mut semi = cond_close + 1;
        while semi < hi && clean[semi].is_whitespace() {
            semi += 1;
        }
        if semi >= hi || clean[semi] != ';' {
            continue;
        }
        let cond = st(&clean[cond_open + 1..cond_close]).trim().to_string();
        let Some(t) = test.search(&cs(&cond), 0) else { continue };
        let cc = cs(&cond);
        let counter = st(&cc[t[2].unwrap()..t[3].unwrap()]);
        let rel = st(&cc[t[4].unwrap()..t[5].unwrap()]);
        let bound = st(&cc[t[6].unwrap()..t[7].unwrap()]).trim().to_string();
        if bound.contains("++") || bound.contains("--") || re(&format!(r"{IDENT}\s*\(")).search(&cs(&bound), 0).is_some() {
            continue;
        }
        let body = st(&clean[brace + 1..end]);
        if names(&body, "continue") {
            continue;
        }
        // the body's last statement
        let trimmed = body.trim_end();
        if !trimmed.ends_with(';') {
            continue;
        }
        let without = &trimmed[..trimmed.len() - 1];
        let from = without.rfind(|c| c == ';' || c == '{' || c == '}').map_or(0, |k| k + 1);
        let last = without[from..].trim().to_string();
        let body_start = brace + 1;
        let stmt_start = body_start + without[..from].chars().count() + (without[from..].chars().count() - without[from..].trim_start().chars().count());
        let stmt_end = body_start + trimmed.chars().count();
        let lc = cs(&last);
        // the pointer and the statement that stays in the body (None: the step was a statement of its own)
        let (pointer, kept): (String, Option<String>) = if let Some(s) = store.search(&lc, 0) {
            let p = st(&lc[s[2].unwrap()..s[3].unwrap()]);
            let eq = s[1].unwrap() - 2; // the `=`
            let value_from = stmt_start + eq + 1;
            let value = st(&source[value_from..stmt_end - 1]).trim().to_string();
            if names(&value, &p) {
                continue;
            }
            (p.clone(), Some(format!("*{p} = {value};")))
        } else if let Some(s) = bare.search(&lc, 0) {
            if without[..from].trim().is_empty() {
                continue;
            }
            (st(&lc[s[2].unwrap()..s[3].unwrap()]), None)
        } else {
            continue;
        };
        if pointer == counter || names(&bound, &pointer) || names(&bound, &counter) {
            continue;
        }
        let stmt_edit = match &kept {
            Some(text) => (stmt_start, stmt_end, cs(text)),
            None => {
                let (a, b) = cut(clean, stmt_start, stmt_end);
                (a, b, vec![])
            }
        };
        // the do-while with both steps in its test
        let comma = format!("++{counter}, {pointer}++, {counter} {rel} {bound}");
        let child = edit(source, &[stmt_edit.clone(), (cond_open + 1, cond_close, cs(&comma))]);
        if child != source && !out.iter().any(|(_, t)| *t == child) {
            out.push((COMMA_FAMILY.to_string(), child));
        }
        // the `for`: `counter = INIT;` earlier in the same block, nothing between naming the counter
        let Some(b) = literal(&bound) else { continue };
        let before = &clean[lo..at];
        let init = re(&format!(r"\b{counter}\s*=\s*(-?\s*(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*)\s*;"));
        let Some(i) = init.find_all(before).into_iter().last() else { continue };
        let (init_start, init_end) = (lo + i[0].unwrap(), lo + i[1].unwrap());
        if init_start > lo && (clean[init_start - 1] == '.' || clean[init_start - 1] == '>' || clean[init_start - 1] == '=') {
            continue;
        }
        let first = st(&clean[lo + i[2].unwrap()..lo + i[3].unwrap()]);
        let Some(a) = literal(&first) else { continue };
        if !holds(a, &rel, b) {
            continue;
        }
        let between = st(&clean[init_end..at]);
        if names(&between, &counter) || between.contains('{') || between.contains('}') || names(&between, "goto") || between.contains(':') {
            continue;
        }
        let (ia, ib) = cut(clean, init_start, init_end);
        let first_src = st(&source[lo + i[2].unwrap()..lo + i[3].unwrap()]).trim().to_string();
        for steps in [format!("{counter}++, {pointer}++"), format!("{pointer}++, {counter}++")] {
            let header = format!("for ({counter} = {first_src}; {counter} {rel} {bound}; {steps}) {{");
            let child = edit(
                source,
                &[(ia, ib, vec![]), (at, brace + 1, cs(&header)), stmt_edit.clone(), (end, semi + 1, cs("}"))],
            );
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((FOR_FAMILY.to_string(), child));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "do_while_post_step_for.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| (f, t.into_iter().collect())).collect()
    }

    // The shape of the IDO -O1 texture builder (185 -> 0): the counter set, an unrelated statement, then the loop.
    const NESTED: &str = "void f(void) {\n    s32 j;\n    s32 i;\n    f32 y;\n    s8 *p;\n\n    p = D;\n    i = 0;\n    do {\n        j = 0;\n        y = (f32)i;\n        do {\n            g(y, j);\n            *p++ = (s8)h(j);\n        } while (++j < 0x10);\n    } while (++i < 0x10);\n}\n";

    #[test]
    fn the_store_step_follows_the_counter() {
        let k = kids(NESTED);
        let comma: Vec<&String> = k.iter().filter(|(f, _)| f == COMMA_FAMILY).map(|(_, t)| t).collect();
        assert_eq!(comma.len(), 1, "{k:?}");
        assert!(comma[0].contains("            *p = (s8)h(j);\n        } while (++j, p++, j < 0x10);"), "{}", comma[0]);
        let fors: Vec<&String> = k.iter().filter(|(f, _)| f == FOR_FAMILY).map(|(_, t)| t).collect();
        assert_eq!(fors.len(), 2, "{k:?}");
        assert_eq!(
            fors[0].as_str(),
            "void f(void) {\n    s32 j;\n    s32 i;\n    f32 y;\n    s8 *p;\n\n    p = D;\n    i = 0;\n    do {\n        y = (f32)i;\n        for (j = 0; j < 0x10; j++, p++) {\n            g(y, j);\n            *p = (s8)h(j);\n        }\n    } while (++i < 0x10);\n}\n"
        );
        assert!(fors[1].contains("for (j = 0; j < 0x10; p++, j++) {"), "{}", fors[1]);
    }

    #[test]
    fn a_bare_step_and_other_relations() {
        let k = kids("void f(u8 *p) {\n    s32 i;\n\n    i = 3;\n    do {\n        g(p, i);\n        p++;\n    } while (++i != 8);\n}\n");
        assert!(k.iter().any(|(f, t)| f == COMMA_FAMILY && t.contains("        g(p, i);\n    } while (++i, p++, i != 8);")), "{k:?}");
        assert!(k.iter().any(|(f, t)| f == FOR_FAMILY && t.contains("    for (i = 3; i != 8; i++, p++) {\n        g(p, i);\n    }\n}")), "{k:?}");
    }

    #[test]
    fn the_for_only_when_its_first_test_holds() {
        // a bound that is not a literal, a first value that fails the test, the counter named in between
        let k = kids("void f(s8 *p, s32 n) {\n    s32 i;\n\n    i = 0;\n    do {\n        *p++ = 1;\n    } while (++i < n);\n}\n");
        assert!(k.iter().all(|(f, _)| f == COMMA_FAMILY) && k.len() == 1, "{k:?}");
        let k = kids("void f(s8 *p) {\n    s32 i;\n\n    i = 20;\n    do {\n        *p++ = 1;\n    } while (++i < 16);\n}\n");
        assert!(k.iter().all(|(f, _)| f == COMMA_FAMILY), "{k:?}");
        let k = kids("void f(s8 *p) {\n    s32 i;\n\n    i = 0;\n    g(i);\n    do {\n        *p++ = 1;\n    } while (++i < 16);\n}\n");
        assert!(k.iter().all(|(f, _)| f == COMMA_FAMILY), "{k:?}");
    }

    #[test]
    fn left_alone() {
        // continue; the value reads the pointer; the counter is the pointer; a step that is not last; a post-increment test
        assert!(kids("void f(s8 *p) {\n    s32 i;\n\n    i = 0;\n    do {\n        if (g()) continue;\n        *p++ = 1;\n    } while (++i < 16);\n}\n").is_empty());
        assert!(kids("void f(s8 *p) {\n    s32 i;\n\n    i = 0;\n    do {\n        *p++ = p[4];\n    } while (++i < 16);\n}\n").is_empty());
        assert!(kids("void f(s8 *p) {\n    s32 i;\n\n    i = 0;\n    do {\n        *p++ = 1;\n        g();\n    } while (++i < 16);\n}\n").is_empty());
        assert!(kids("void f(s8 *p) {\n    s32 i;\n\n    i = 0;\n    do {\n        *p++ = 1;\n    } while (i++ < 16);\n}\n").is_empty());
    }

    #[test]
    fn dispatch_decodes_its_arguments() {
        // as code points without a prefix, as the registry passes them, and as `u:` text
        let hex = |t: &str| t.chars().map(|c| format!("{:x}", c as u32)).collect::<Vec<_>>().join(".");
        let answer = dispatch("do_while_post_step_for.variants", &[&hex(NESTED), &hex("f")]).unwrap();
        assert_ne!(answer, "[]");
        let answer = dispatch("do_while_post_step_for.variants", &["u:void f(s8 *p) {\n    s32 i;\n\n    i = 0;\n    do {\n        *p++ = 1;\n    } while (++i < 16);\n}\n", "u:f"]).unwrap();
        assert_ne!(answer, "[]");
        assert!(dispatch("other.variants", &[]).is_none());
    }
}
