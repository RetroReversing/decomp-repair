//! Rust-only repair: a cursor m2c rotated to the end of a `do` loop (`c = base; do { i += 1; ..c..; c = base + i; }
//! while (i < n);`) written as the set at the top of the body it came from (`do { c = base + i; i += 1; ..c..; }`).
//!
//! The target computes the cursor at the head of every iteration from the counter's old value (`addu $v0, $a0, $v1`
//! before the `addiu $v1, $v1, 1`, and reorg copies it into the backedge's delay slot). m2c instead peels the first
//! value out of the loop as a copy of the base and recomputes the next one after the step: the copy before the loop
//! is a second set, which gives the cursor a register of its own (`move $a1, $a0`) where the target has none. Both are
//! the same program when the counter is 0 at the loop's entry (the peeled value is `base + 0`), nothing but the body
//! changes the counter (the loop test only reads it), the body has no `continue` (which would skip m2c's refresh), and
//! the cursor is not read after the loop (its last value differs by one step).
//!
//! Measured on an N64 game's 13-instruction record reset (SN GCC 2.8.1 `-G0 -mips3 -O2 -mgas -meb -mcpu=VR4300
//! -mhard-float -mfp64`): the saved best went 215 -> 0 with this child alone.
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "rotated_cursor_top_set";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn esc(name: &str) -> String {
    name.to_string()
}

/// Assignments to `name` other than comparisons (`=`, `+=`, ...) and its `++`/`--` steps in `text`.
fn writes(text: &[char], name: &str) -> usize {
    let n = esc(name);
    let set = re(&format!(r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)"));
    let step = re(&format!(r"(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"));
    set.find_all(text).len() + step.find_all(text).len()
}

fn mentions(text: &[char], name: &str) -> usize {
    re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(text).len()
}

/// Brace depth never drops below zero and ends at zero.
fn balanced(text: &[char]) -> bool {
    let mut depth = 0i32;
    for &c in text {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let offset = part.opening + 1;
    let head = re_m(&format!(
        r"(^[ \t]*({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*;[ \t]*\n)[ \t]*do[ \t]*\{{[ \t]*\n"
    ));
    let mut out = vec![];
    for hit in finditer(&head, body, 0, body.len()) {
        let g = |i| group(body, &hit, i).iter().collect::<String>();
        let (cursor, base) = (g(2), g(3));
        if cursor == base {
            continue;
        }
        let after = span(&hit, 0).1;
        let refresh_re = re_m(&format!(
            r"(^([ \t]*){cursor}[ \t]*=[ \t]*{base}[ \t]*\+[ \t]*({IDENT})[ \t]*;[ \t]*\n)[ \t]*\}}[ \t]*while[ \t]*\(([^;{{}}]*)\)[ \t]*;"
        ));
        let rest = &body[after..];
        let Some(refresh) = refresh_re.search(rest, 0) else {
            continue;
        };
        let rg = |i| group(rest, &refresh, i).iter().collect::<String>();
        let (indent, counter, test) = (rg(2), rg(3), rg(4));
        if counter == cursor || counter == base {
            continue;
        }
        let (rs, re_end) = span(&refresh, 1);
        let loop_body = &rest[..rs];
        let tail = &rest[span(&refresh, 0).1..];
        // The refresh closes this `do`; the body has no jumps that skip it or enter it.
        let text: String = loop_body.iter().collect();
        if !balanced(loop_body)
            || text.contains("continue")
            || text.contains("goto")
            || re(r"(?m)^[ \t]*\w+[ \t]*:[^:]").find_all(loop_body).len() > 0
        {
            continue;
        }
        // The loop test only reads the counter.
        let test_text: Vec<char> = test.chars().collect();
        if writes(&test_text, &counter) > 0 || test.contains("++") || test.contains("--") {
            continue;
        }
        // The cursor: declared once, set only by the peel and the refresh, read in the body and never after.
        let prefix = &body[..span(&hit, 1).0];
        if writes(body, &cursor) != 2
            || address_taken(body, &cs(&cursor))
            || mentions(tail, &cursor) != 0
            || mentions(loop_body, &cursor) == 0
            || mentions(prefix, &cursor) != 1
        {
            continue;
        }
        // The base never changes in the function.
        if writes(body, &base) != 0 || address_taken(body, &cs(&base)) {
            continue;
        }
        // The counter is 0 at the loop's entry: its last mention before the peel is `counter = 0;`, with only
        // straight-line code (and `do { } while (0)` fences) after it.
        if address_taken(body, &cs(&counter)) {
            continue;
        }
        let ms = re(&format!(r"(?<![\w.>]){counter}\b")).find_all(prefix);
        let Some(last) = ms.last() else {
            continue;
        };
        let from: String = prefix[span(last, 0).0..].iter().collect();
        let Some(rest_init) = from[counter.len()..].trim_start().strip_prefix('=') else {
            continue;
        };
        let Some((lit, between)) = rest_init.split_once(';') else {
            continue;
        };
        if lit.trim() != "0" {
            continue;
        }
        let fence = re(r"\}\s*while\s*\(\s*0\s*\)\s*;");
        let between_chars: Vec<char> = between.chars().collect();
        let stripped: String = {
            let mut s = between_chars.clone();
            for m in fence.find_all(&between_chars).iter().rev() {
                let (a, b) = span(m, 0);
                s.drain(a..b);
            }
            s.into_iter().collect()
        };
        if stripped.contains(['{', '}', ':']) || stripped.contains("goto") {
            continue;
        }
        let peel = span(&hit, 1);
        let top: Vec<char> = format!("{indent}{cursor} = {base} + {counter};\n").chars().collect();
        let child = edit(
            source,
            &[
                (offset + peel.0, offset + peel.1, vec![]),
                (offset + after, offset + after, top),
                (offset + after + rs, offset + after + re_end, vec![]),
            ],
        );
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "rotated_cursor_top_set.variants" => Some(list(
            &variants(&text(args[0]), &text(args[1])),
            |(family, child)| tuple(&[s(family), s(child)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(void *arg0) {\n    s32 var_v1;\n    void *var_v0;\n\n    do { var_v1 = 0; } while (0);\n    M2C_FIELD(arg0, s8 *, 9) = 0;\n    var_v0 = arg0;\n    do {\n        do { var_v1 += 1; } while (0);\n        M2C_FIELD(var_v0, s8 *, 0xF) = 0;\n        M2C_FIELD(var_v0, s8 *, 6) = 0;\n        var_v0 = arg0 + var_v1;\n    } while (var_v1 < 3);\n    M2C_FIELD(arg0, s8 *, 0xD) = 0;\n}\n";

    #[test]
    fn sets_the_cursor_at_the_top_of_the_body() {
        let expected = SOURCE
            .replace("    var_v0 = arg0;\n    do {\n", "    do {\n        var_v0 = arg0 + var_v1;\n")
            .replace("        var_v0 = arg0 + var_v1;\n    } while", "    } while");
        assert_eq!(variants(&cs(SOURCE), &cs("f")), vec![(cs(FAMILY), cs(&expected))]);
    }

    #[test]
    fn refuses_unfaithful_shapes() {
        for (before, after) in [
            ("var_v1 = 0;", "var_v1 = 1;"),
            ("} while (var_v1 < 3);", "} while (var_v1++ < 3);"),
            ("M2C_FIELD(var_v0, s8 *, 6) = 0;", "if (g) continue;"),
            ("M2C_FIELD(arg0, s8 *, 0xD) = 0;", "M2C_FIELD(var_v0, s8 *, 0xD) = 0;"),
            ("M2C_FIELD(arg0, s8 *, 9) = 0;", "arg0 = h();"),
            ("M2C_FIELD(var_v0, s8 *, 6) = 0;", "var_v0 += 2;"),
            ("    do { var_v1 = 0; } while (0);\n", "    if (g) { var_v1 = 0; }\n"),
        ] {
            assert!(variants(&cs(&SOURCE.replace(before, after)), &cs("f")).is_empty(), "{after}");
        }
    }
}
