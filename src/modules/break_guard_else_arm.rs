//! break_guard_else_arm: a loop exit written as a guard followed by one statement (`if (!ch) break; ++count;`),
//! written as the `if`/`else` with the statement in the taken arm (`if (ch) { ++count; } else { break; }`).
//!
//! The two spellings are the same program, but GCC 2.x lays the loop out differently: with the guard form the
//! statement after the `break` test is a block of its own that jump.c and cse thread into, and in a
//! `do { ...; if (!ch) break; ++count; } while (--width > 0);` the whole body was copied once in front of the loop
//! (the first iteration peeled off); the `if`/`else` form keeps the loop as written. Found matching a 690-instruction
//! N64 scanf worker (SN64 GCC 2.8.1 `-O2 -mfp64`): the `%c` copy loop (`*out++ = ch; ch = *in++; if (!ch) break;
//! ++read;`) came out peeled and rotated; the `else break` form gave the target's single loop (3958 -> 2908), and the
//! same rewrite of its no-store twin two steps later (with `out` made a plain pointer) 2908 -> 1682.
//!
//! Only a guard whose condition is `!x`, `!(...)` or `x == 0`, that is not the `else` of another `if` nor the body of
//! a control statement, followed by one expression statement. One child per site, and every site at once first.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "break_guard_else_arm",
    families: &["break_guard_else_arm"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "break_guard_else_arm";
const LIMIT: usize = 8;
const KEYWORDS: &[&str] = &["if", "else", "while", "for", "do", "switch", "return", "break", "continue", "goto", "case", "default"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The condition with its leading `!` (or trailing `== 0`) taken away, or None when it is no negated test.
fn positive(cond: &str) -> Option<String> {
    let c = cond.trim();
    if let Some(rest) = c.strip_prefix('!') {
        let rest = rest.trim();
        if rest.starts_with('=') {
            return None;
        }
        if re(&format!(r"\A{IDENT}\Z")).search(&cs(rest), 0).is_some() {
            return Some(rest.to_string());
        }
        let r = cs(rest);
        if r.first() == Some(&'(') && close_paren(&r, 0) == Some(r.len()) {
            return Some(rest.to_string());
        }
        return None;
    }
    let m = re(&format!(r"\A({IDENT})\s*==\s*0\Z")).search(&cs(c), 0)?;
    let (a, b) = (m[2].unwrap(), m[3].unwrap());
    Some(c[a..b].to_string())
}

/// `(start, end, replacement)` for each guard in the function.
fn sites(source: &[char], name: &[char]) -> Vec<(usize, usize, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let head = re(r"\bif\s*\(");
    let guard = re(r"\s*(?:\{\s*break\s*;\s*\}|break\s*;)");
    let stmt = re(r"\s*([^;{}:]+;)");
    let mut out = vec![];
    let mut at = lo;
    while let Some(m) = head.search_from(clean, at, false) {
        let start = m[0].unwrap();
        if start >= hi {
            break;
        }
        at = m[1].unwrap();
        let open = m[1].unwrap() - 1;
        let Some(close) = close_paren(clean, open) else { continue };
        if close > hi {
            continue;
        }
        // not the `else` of another `if`, nor the unbraced body of a control statement
        let before: String = st(&clean[lo..start]);
        let before = before.trim_end();
        if !(before.is_empty() || before.ends_with([';', '{', '}', ':'])) || before.ends_with("else") {
            continue;
        }
        let Some(pos) = positive(&st(&source[open + 1..close - 1])) else { continue };
        let Some(g) = guard.match_at(clean, close) else { continue };
        let gend = g[1].unwrap();
        let Some(s) = stmt.match_at(clean, gend) else { continue };
        let (ss, se) = (s[2].unwrap(), s[3].unwrap());
        if se > hi {
            continue;
        }
        let statement = st(&source[ss..se]);
        let word: String = statement.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if KEYWORDS.contains(&word.as_str()) {
            continue;
        }
        let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: String = source[line..start].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
        let text = format!("if ({pos}) {{\n{indent}    {statement}\n{indent}}} else {{\n{indent}    break;\n{indent}}}");
        out.push((start, se, cs(&text)));
        at = se;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let found = sites(source, name);
    let mut out: Vec<(String, Text)> = vec![];
    if found.len() > 1 {
        out.push((FAMILY.to_string(), edit(source, &found)));
    }
    for site in &found {
        out.push((FAMILY.to_string(), edit(source, std::slice::from_ref(site))));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "break_guard_else_arm.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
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
    fn the_statement_after_the_guard_moves_into_the_taken_arm() {
        let k = kids("s32 f(u8 *in, u8 *out, s32 n) {\n    s32 ch;\n    s32 read;\n\n    read = 0;\n    ch = *in++;\n    do {\n        *(out++) = ch;\n        ch = *(in++);\n        if (!ch)\n        {\n            break;\n        }\n        ++read;\n    } while ((--n) > 0);\n    return read;\n}\n");
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(
            k[0].contains("        if (ch) {\n            ++read;\n        } else {\n            break;\n        }\n    } while ((--n) > 0);"),
            "{}",
            k[0]
        );
    }

    #[test]
    fn every_site_at_once_then_each() {
        let k = kids("s32 f(u8 *in) {\n    s32 ch;\n    s32 n;\n\n    n = 0;\n    while (1) {\n        ch = *in++;\n        if (ch == 0) break;\n        n++;\n        if (!(ch - 9)) break;\n        n += 2;\n    }\n    return n;\n}\n");
        assert_eq!(k.len(), 3, "{k:?}");
        assert!(k[0].contains("if (ch) {\n            n++;\n        } else {") && k[0].contains("if ((ch - 9)) {\n            n += 2;"), "{}", k[0]);
        assert!(k[1].contains("if (ch) {") && k[1].contains("if (!(ch - 9)) break;"), "{}", k[1]);
        assert!(k[2].contains("if (ch == 0) break;") && k[2].contains("if ((ch - 9)) {"), "{}", k[2]);
    }

    #[test]
    fn other_shapes_are_left_alone() {
        // a positive test, an else-if guard, a guard as an unbraced body, a control statement after it, a call condition
        assert!(kids("void f(s32 a) {\n    while (1) {\n        if (a) break;\n        a++;\n    }\n}\n").is_empty());
        assert!(kids("void f(s32 a, s32 b) {\n    while (1) {\n        if (b) a--;\n        else if (!a) break;\n        a++;\n    }\n}\n").is_empty());
        assert!(kids("void f(s32 a, s32 b) {\n    while (1) {\n        if (b) if (!a) break;\n        a++;\n    }\n}\n").is_empty());
        assert!(kids("void f(s32 a) {\n    while (1) {\n        if (!a) break;\n        if (a > 3) a = 0;\n    }\n}\n").is_empty());
        assert!(kids("void f(s32 a) {\n    while (1) {\n        if (!g(a)) break;\n        a++;\n    }\n}\n").is_empty());
    }
}
