//! loop_ref_weight_fence: an assignment inside a loop wrapped in a one-shot `do { .. } while (0);`, alone or together
//! with the other assignments to the same variable, so the variables it reads and writes count for more when the
//! register allocator ranks them.
//!
//! flow.c counts each reference of a pseudo weighted by the loop depth of the insn, and a `do { } while (0)` opens a
//! loop of its own (its NOTE_INSN_LOOP_BEG raises the depth), while global.c allocates pseudos in the order of
//! `floor_log2(refs) * refs / live_length`. Wrapping a statement raises the priority of exactly the pseudos it
//! mentions, without moving an instruction. On a 775-instruction results-menu drawer (SN64 GCC 2.7.2, `-G0 -mips3 -O1`)
//! a narrowed parameter, its `- 8` and a `0x1000` constant were all invariants of the outer loop and came out in each
//! other's registers; wrapping the two uses of the derived values (both assignments to one temporary) put them in the
//! target's order (65 -> 40), and wrapping the inner counter's increment put it above the slot tier it was tied with
//! (with that tier split from an unrelated variable, 40 -> 10). The fence is scaffolding (it changes no behaviour);
//! the counts are from the passes.py allocation table.
//!
//! Children: local assignment groups and individual assignments, followed by narrow scaled field-store candidates.
use super::{cs, csource, RustRepairMeta};

const FAMILY: &str = "loop_ref_weight_fence";
const LIMIT: usize = 32;
const FIELD_STORE_LIMIT: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 175,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const SKIP: &[&str] = &[
    "if", "else", "while", "for", "do", "return", "goto", "switch", "case", "default", "break", "continue", "s8", "u8",
    "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "int", "char", "short", "long", "unsigned", "signed", "float",
    "double", "void", "struct", "union", "const", "volatile", "register", "static",
];

fn ok(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn close(b: &[u8], at: usize, open: u8, shut: u8) -> Option<usize> {
    let mut depth = 0;
    for (i, &c) in b.iter().enumerate().skip(at) {
        if c == open {
            depth += 1;
        } else if c == shut {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn word_at(b: &[u8], at: usize, w: &str) -> bool {
    let wb = w.as_bytes();
    b.len() >= at + wb.len()
        && &b[at..at + wb.len()] == wb
        && (at == 0 || !ok(b[at - 1]))
        && !b.get(at + wb.len()).is_some_and(|&c| ok(c))
}

/// The bodies (`{` .. just past `}`) of the real loops in `b[from..to]`.
fn loop_bodies(b: &[u8], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for i in from..to {
        let body = if word_at(b, i, "do") {
            Some(skip_ws(b, i + 2))
        } else if word_at(b, i, "while") || word_at(b, i, "for") {
            let p = skip_ws(b, i + if b[i] == b'w' { 5 } else { 3 });
            if b.get(p) != Some(&b'(') {
                None
            } else {
                close(b, p, b'(', b')').map(|q| skip_ws(b, q))
            }
        } else {
            None
        };
        if let Some(open) = body {
            if b.get(open) == Some(&b'{') {
                if let Some(end) = close(b, open, b'{', b'}') {
                    // a one-shot `do { } while (0)` is a fence, not a loop to search
                    let w = skip_ws(b, end);
                    let zero = word_at(b, i, "do") && b[w..].starts_with(b"while (0)");
                    if !zero {
                        out.push((open, end));
                    }
                }
            }
        }
    }
    out
}

/// A computed record-bound store can carry the narrowed count across intervening calls.
fn scaled_field_store(stmt: &str) -> bool {
    if !stmt.starts_with("M2C_FIELD(") {
        return false;
    }
    let Some(end) = close(stmt.as_bytes(), "M2C_FIELD".len(), b'(', b')') else { return false };
    let Some(rhs) = stmt[end..].trim_start().strip_prefix('=') else { return false };
    !rhs.starts_with('=') && !rhs.contains(['{', '}', '?']) && rhs.contains("<<") && rhs.contains('+')
}

/// The assignments in `b[open+1..end-1]`: (start, end past `;`, assigned name).
/// A field store has an empty name because only scalar locals participate in groups.
fn assignments(b: &[u8], open: usize, end: usize) -> Vec<(usize, usize, String)> {
    let mut out = vec![];
    let mut i = open + 1;
    let mut start = i;
    let mut paren = 0;
    while i < end - 1 {
        match b[i] {
            b'(' => paren += 1,
            b')' => paren -= 1,
            b'{' | b'}' if paren == 0 => start = i + 1,
            b':' if paren == 0 => start = i + 1,
            b';' if paren == 0 => {
                let s = skip_ws(b, start);
                let stmt = std::str::from_utf8(&b[s..i]).unwrap_or("");
                let first: String = stmt.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                let lhs_end = first.len();
                let rest = stmt[lhs_end..].trim_start();
                let assigns = ["=", "+=", "-=", "|=", "&=", "^=", "<<=", ">>="].iter().any(|op| {
                    rest.starts_with(op) && !rest.starts_with("==")
                });
                if !first.is_empty()
                    && !first.as_bytes()[0].is_ascii_digit()
                    && !SKIP.contains(&first.as_str())
                    && assigns
                    && !stmt.contains(['{', '}'])
                    && !stmt.contains('?')
                {
                    out.push((s, i + 1, first));
                } else if first == "M2C_FIELD" && scaled_field_store(stmt) {
                    out.push((s, i + 1, String::new()));
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// `(family, child)`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    if !text.is_ascii() {
        return out;
    }
    let b = text.as_bytes();
    let Some(head) = text.find(&format!("{name}(")) else { return out };
    let Some(open) = text[head..].find('{').map(|p| p + head) else { return out };
    let Some(end) = close(b, open, b'{', b'}') else { return out };
    let mut seen: Vec<(usize, usize, String)> = vec![];
    for (lo, le) in loop_bodies(b, open, end) {
        for a in assignments(b, lo, le) {
            if !seen.iter().any(|s| s.0 == a.0) {
                seen.push(a);
            }
        }
    }
    seen.sort();
    let wrap = |spans: &[(usize, usize)]| -> String {
        let mut t = text.clone();
        let mut spans = spans.to_vec();
        spans.sort();
        for &(s, e) in spans.iter().rev() {
            let inner = t[s..e].to_string();
            t.replace_range(s..e, &format!("do {{ {inner} }} while (0);"));
        }
        t
    };
    let push = |t: String, out: &mut Vec<(Vec<char>, Vec<char>)>, limit: usize| {
        let item = (cs(FAMILY), cs(&t));
        if !out.contains(&item) && out.len() < limit {
            out.push(item);
        }
    };
    // sets of assignments to one variable first (fewer, and the ones that paid off together)
    let mut names: Vec<&String> = vec![];
    for s in seen.iter().filter(|s| !s.2.is_empty()) {
        if !names.contains(&&s.2) {
            names.push(&s.2);
        }
    }
    for n in names {
        let spans: Vec<(usize, usize)> = seen.iter().filter(|s| &s.2 == n).map(|s| (s.0, s.1)).collect();
        if spans.len() >= 2 {
            push(wrap(&spans), &mut out, LIMIT);
        }
    }
    for s in seen.iter().filter(|s| !s.2.is_empty()) {
        push(wrap(&[(s.0, s.1)]), &mut out, LIMIT);
    }
    if seen.iter().any(|s| s.2.is_empty()) {
        let code: String = csource::blank(source).into_iter().collect();
        let limit = out.len() + FIELD_STORE_LIMIT;
        for s in seen.iter().filter(|s| s.2.is_empty()) {
            if scaled_field_store(&code[s.0..s.1 - 1]) {
                push(wrap(&[(s.0, s.1)]), &mut out, limit);
            }
            if out.len() == limit {
                break;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_ref_weight_fence.variants" => {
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
    fn wraps_loop_assignments_alone_and_by_variable() {
        let src = "void f(void)\n{\n  i = 0;\n  do\n  {\n    t = a + s;\n    g(t);\n    if (c) {\n      t = s + b; u = t + 8;\n    }\n    i += 1;\n  }\n  while (i < n);\n  t = 0;\n}\n";
        let out = run(src);
        assert!(out[0].contains("do { t = a + s; } while (0);") && out[0].contains("do { t = s + b; } while (0); u = t + 8;"), "{}", out[0]);
        assert!(out.iter().any(|c| c.contains("do { i += 1; } while (0);") && !c.contains("do { t =")), "{out:#?}");
        assert!(out.iter().all(|c| !c.contains("do { i = 0; }") && !c.contains("do { t = 0; }")), "{out:#?}");
        assert_eq!(out.len(), 5, "{out:#?}");
    }

    #[test]
    fn leaves_one_shot_fences_and_code_outside_loops_alone() {
        assert!(run("void f(void)\n{\n  t = 1;\n  do\n  {\n    t = 2;\n  }\n  while (0);\n}\n").is_empty());
        assert!(run("void f(void)\n{\n  while (i < n) {\n    g(i);\n    if (x == 1) h();\n  }\n}\n").is_empty());
    }

    #[test]
    fn wraps_scaled_field_store_without_grouping_other_fields() {
        let store = "M2C_FIELD(state, int *, 8) = cursor + (count << 5);";
        let src = format!(
            "void f(void) {{ while (n--) {{ {store} M2C_FIELD(state, int *, 12) = cursor; \
             M2C_FIELD(state, int *, 16) == cursor + (count << 5); }} }}"
        );
        assert_eq!(run(&src), [src.replace(store, &format!("do {{ {store} }} while (0);"))]);
    }
}
