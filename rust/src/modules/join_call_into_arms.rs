//! Rust-only repair: a call statement written once after an `if`/`else` chain, written at the end of each arm.
//!
//! When every arm of a chain ends with the same call, the final jump pass cross-jumps the copies into one `jal`, and m2c
//! reads that back as one call after the chain. The object code is the same, but the source the compiler saw had the
//! call in each arm: before jump2 merged them every copy was its own use of the call's operands, so each operand local
//! counted more references in global.c's priorities (refs / live length). A 683-instruction save-file menu (SN64 GCC
//! 2.8.1, `-O2`) had `if (state) { ...; sprintf(buf, ...); } else { ...; sprintf(buf, ...); } draw(buf, ...);` in a
//! loop: writing `draw` in both arms raised the buffer pointer above the loop counter in the allocation order,
//! 345 -> 80.
//!
//! The sibling `call_into_each_arm` (Python) needs an argument the arms assign; this one takes any call statement after
//! a braced chain that ends in a plain `else`, copies it to the end of every arm that falls through to it (an arm ending
//! in `return`, `goto`, `break` or `continue` is left alone; then the chain is skipped) and removes the original.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "join_call_into_arms",
    families: &["join_call_into_arms"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "join_call_into_arms";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn open_of(clean: &[char], close: usize) -> Option<usize> {
    let (o, c) = match clean.get(close)? {
        '}' => ('{', '}'),
        ')' => ('(', ')'),
        _ => return None,
    };
    let mut depth = 0i64;
    let mut i = close as i64;
    while i >= 0 {
        let ch = clean[i as usize];
        if ch == c {
            depth += 1;
        } else if ch == o {
            depth -= 1;
            if depth == 0 {
                return Some(i as usize);
            }
        }
        i -= 1;
    }
    None
}

fn back_ws(clean: &[char], mut i: usize) -> usize {
    while i > 0 && clean[i - 1].is_whitespace() {
        i -= 1;
    }
    i
}

fn word_before(clean: &[char], end: usize, w: &str) -> bool {
    let n = w.len();
    end >= n && s(&clean[end - n..end]) == w && (end == n || !(clean[end - n - 1].is_alphanumeric() || clean[end - n - 1] == '_'))
}

/// The arms (open, close) of the braced `if`/`else` chain whose last arm, a plain `else`, closes at `close`.
fn chain_arms(clean: &[char], close: usize) -> Option<Vec<(usize, usize)>> {
    let mut arms = vec![];
    let open = open_of(clean, close)?;
    let k = back_ws(clean, open);
    if !word_before(clean, k, "else") {
        return None;
    }
    arms.push((open, close));
    let mut before_else = back_ws(clean, k - 4);
    loop {
        if before_else == 0 || clean[before_else - 1] != '}' {
            return None;
        }
        let c = before_else - 1;
        let o = open_of(clean, c)?;
        let k = back_ws(clean, o);
        if k == 0 || clean[k - 1] != ')' {
            return None;
        }
        let po = open_of(clean, k - 1)?;
        let j = back_ws(clean, po);
        if !word_before(clean, j, "if") {
            return None;
        }
        arms.push((o, c));
        let j2 = back_ws(clean, j - 2);
        if word_before(clean, j2, "else") {
            before_else = back_ws(clean, j2 - 4);
            continue;
        }
        break;
    }
    arms.reverse();
    Some(arms)
}

fn line_start(text: &[char], at: usize) -> usize {
    text[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

/// Whether the arm's last statement leaves it (so it never reaches the call after the chain).
fn leaves(clean: &[char], open: usize, close: usize) -> bool {
    let body = s(&clean[open + 1..close]);
    let last = body.trim_end().trim_end_matches(';');
    let tail: String = last.rsplit(|c| c == ';' || c == '{' || c == '}').next().unwrap_or("").trim().to_string();
    ["return", "goto", "break", "continue"].iter().any(|w| tail == *w || tail.starts_with(&format!("{w} ")) || tail.starts_with(&format!("{w}(")))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out: Vec<(Text, Text)> = vec![];
    let call = re(r"\}[ \t]*\n([ \t]*)([A-Za-z_]\w*)\s*\(");
    for m in finditer(&call, clean, part.opening, part.end) {
        let close = m[0].unwrap();
        let callee = s(&clean[m[4].unwrap()..m[5].unwrap()]);
        if ["if", "while", "for", "switch", "return", "sizeof", "do"].contains(&callee.as_str()) {
            continue;
        }
        let stmt_start = m[4].unwrap();
        let paren = m[1].unwrap() - 1;
        let mut depth = 0i64;
        let mut pclose = None;
        for (i, &ch) in clean.iter().enumerate().skip(paren) {
            if ch == '(' {
                depth += 1;
            } else if ch == ')' {
                depth -= 1;
                if depth == 0 {
                    pclose = Some(i);
                    break;
                }
            }
        }
        let Some(pclose) = pclose else { continue };
        let mut semi = pclose + 1;
        while semi < clean.len() && (clean[semi] == ' ' || clean[semi] == '\t') {
            semi += 1;
        }
        if clean.get(semi) != Some(&';') {
            continue;
        }
        let Some(arms) = chain_arms(clean, close) else { continue };
        let stmt = s(&source[stmt_start..semi + 1]);
        let mut edits = vec![];
        let mut copied = 0;
        for &(o, c) in &arms {
            if leaves(clean, o, c) {
                continue;
            }
            // the arm's own indentation: its last non-blank line's
            let body_ind: String = {
                let ls = line_start(source, c);
                let closing_ind: String = source[ls..c].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
                format!("{closing_ind}    ")
            };
            let ls = line_start(source, c);
            if source[ls..c].iter().all(|c| *c == ' ' || *c == '\t') {
                edits.push((ls, ls, cs(&format!("{body_ind}{stmt}\n"))));
            } else {
                edits.push((c, c, cs(&format!(" {stmt} "))));
            }
            copied += 1;
        }
        if copied == 0 {
            continue;
        }
        // remove the original statement and its line
        let ls = line_start(source, stmt_start);
        let mut le = semi + 1;
        while le < source.len() && source[le] != '\n' {
            le += 1;
        }
        let rest_blank = source[semi + 1..le].iter().all(|c| c.is_whitespace());
        if rest_blank && source[ls..stmt_start].iter().all(|c| *c == ' ' || *c == '\t') {
            edits.push((ls, (le + 1).min(source.len()), vec![]));
        } else {
            edits.push((stmt_start, semi + 1, vec![]));
        }
        let cand = edit(source, &edits);
        if cand != source {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_call_into_arms.variants" => {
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
    fn copies_the_call_into_both_arms() {
        let src = "void f(s32 a, char *b) {\n    if (a != 0) {\n        g(b, a);\n    } else {\n        g(b, 0);\n    }\n    h(b, 0xF5, a);\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        let t = s(&res[0].1);
        assert_eq!(t, "void f(s32 a, char *b) {\n    if (a != 0) {\n        g(b, a);\n        h(b, 0xF5, a);\n    } else {\n        g(b, 0);\n        h(b, 0xF5, a);\n    }\n}\n");
    }

    #[test]
    fn copies_into_an_else_if_chain_and_skips_a_returning_arm() {
        let src = "void f(s32 a, char *b) {\n    if (a == 1) {\n        g(b, a);\n    } else if (a == 2) {\n        return;\n    } else {\n        g(b, 0);\n    }\n    h(b);\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        let t = s(&res[0].1);
        assert_eq!(t.matches("h(b);").count(), 2, "{t}");
        assert!(t.contains("return;\n    } else {"), "{t}");
    }

    #[test]
    fn leaves_a_call_after_an_if_without_else() {
        let src = "void f(s32 a, char *b) {\n    if (a != 0) {\n        g(b, a);\n    }\n    h(b);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
