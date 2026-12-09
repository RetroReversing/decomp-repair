//! loop_test_read_hoist: a `while` whose test reads the next value (`while ((c = *p++) != 0 && c != ']') { ... }`),
//! written with the read before the loop and again at the end of the body
//! (`c = *p++; while (c != 0 && c != ']') { ...; c = *p++; }`).
//!
//! Both are one program. GCC 2.x moves a `while` test to the bottom and jump.c copies it back in front of the loop
//! (`duplicate_loop_exit_test`); when the copy in front and the test at the bottom come out as the same instructions,
//! the cross-jumping pass after reload (jump2) merges them again, and the loop is entered with a `j` to its bottom
//! test where the target reads the first value in front of the loop. Read once before the loop and once at the end of
//! the body, the two reads are the source's own and stay where they are. Found matching a 690-instruction N64 scanf
//! worker (SN64 GCC 2.8.1 `-O2 -mfp64`): the scan-set parser `while (((conversion = *(format++)) != 0) &&
//! (conversion != ']'))` was entered with `j` to its test; hoisted it read `lbu; beqz; addiu` in front as the target
//! does (1175 -> 995).
//!
//! Only a braced body with no `continue` (a `continue` would skip the read at its end), and a first operand of the
//! form `(v = E)`, `(v = E) != 0` or `v = E` with a plain variable. One child per loop.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_test_read_hoist",
    families: &["loop_test_read_hoist"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "loop_test_read_hoist";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `text` without parentheses that wrap all of it.
fn unwrap(text: &str) -> String {
    let mut t = text.trim().to_string();
    loop {
        let c = cs(&t);
        if c.first() == Some(&'(') && close_paren(&c, 0) == Some(c.len()) {
            t = st(&c[1..c.len() - 1]).trim().to_string();
        } else {
            return t;
        }
    }
}

/// The top-level `&&` operands of `cond`.
fn conjuncts(cond: &str) -> Vec<String> {
    let c = cs(cond);
    let (mut depth, mut start, mut parts) = (0i64, 0usize, vec![]);
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '(' => depth += 1,
            ')' => depth -= 1,
            '&' if depth == 0 && c.get(i + 1) == Some(&'&') => {
                parts.push(st(&c[start..i]).trim().to_string());
                start = i + 2;
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(st(&c[start..]).trim().to_string());
    parts
}

/// `(variable, read, tested as != 0)` for a first operand that assigns a plain variable.
fn read_of(first: &str) -> Option<(String, String, bool)> {
    let mut f = unwrap(first);
    let mut nonzero = false;
    let ne = re(r"\A(.*?)\s*!=\s*0\Z");
    if let Some(m) = ne.search(&cs(&f), 0) {
        let inner = st(&cs(&f)[m[2].unwrap()..m[3].unwrap()]);
        let ic = cs(inner.trim());
        if ic.first() == Some(&'(') && close_paren(&ic, 0) == Some(ic.len()) {
            f = unwrap(&inner);
            nonzero = true;
        } else {
            return None;
        }
    }
    let m = re(&format!(r"\A({IDENT})\s*=(?!=)\s*(.+)\Z")).search(&cs(&f), 0)?;
    let fc = cs(&f);
    let var = st(&fc[m[2].unwrap()..m[3].unwrap()]);
    let read = st(&fc[m[4].unwrap()..m[5].unwrap()]).trim().to_string();
    // the read is one expression: no top-level comma or second assignment
    let mut depth = 0i64;
    for (k, ch) in read.chars().enumerate() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' | '?' if depth == 0 => return None,
            '=' if depth == 0 => {
                let r: Vec<char> = read.chars().collect();
                let prev = if k > 0 { r[k - 1] } else { ' ' };
                let next = r.get(k + 1).copied().unwrap_or(' ');
                if !matches!(prev, '=' | '!' | '<' | '>') && next != '=' {
                    return None;
                }
            }
            _ => {}
        }
    }
    if re(&format!(r"\b{var}\b")).search(&cs(&read), 0).is_some() {
        return None;
    }
    Some((var, read, nonzero))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let head = re(r"\bwhile\s*\(");
    let brace = re(r"\s*\{");
    let mut out: Vec<(String, Text)> = vec![];
    let mut at = lo;
    while let Some(m) = head.search_from(clean, at, false) {
        let start = m[0].unwrap();
        if start >= hi {
            break;
        }
        at = m[1].unwrap();
        let open = m[1].unwrap() - 1;
        let Some(cclose) = close_paren(clean, open) else { continue };
        let Some(b) = brace.match_at(clean, cclose) else { continue };
        let bopen = b[1].unwrap() - 1;
        let Some(bclose) = close(clean, bopen, '{', '}') else { continue };
        if bclose > hi + 1 {
            continue;
        }
        let body_clean = st(&clean[bopen + 1..bclose - 1]);
        if re(r"\bcontinue\b").search(&cs(&body_clean), 0).is_some() {
            continue;
        }
        let parts = conjuncts(&st(&source[open + 1..cclose - 1]));
        let Some((var, read, nonzero)) = read_of(&parts[0]) else { continue };
        let first = if nonzero { format!("({var} != 0)") } else { var.clone() };
        let cond = std::iter::once(first).chain(parts[1..].iter().cloned()).collect::<Vec<_>>().join(" && ");
        let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: String = source[line..start].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
        let inner = st(&source[bopen + 1..bclose - 1]);
        let body_indent: String = inner
            .lines()
            .find(|l| !l.trim().is_empty())
            .map(|l| l.chars().take_while(|c| *c == ' ' || *c == '\t').collect())
            .unwrap_or_else(|| format!("{indent}    "));
        let trimmed = inner.trim_end();
        let head_text = st(&source[start..bopen + 1]).replacen(&st(&source[open..cclose]), &format!("({cond})"), 1);
        let text = format!("{var} = {read};\n{indent}{head_text}{trimmed}\n{body_indent}{var} = {read};\n{indent}}}");
        let child = edit(source, &[(start, bclose, cs(&text))]);
        if child != source && !out.iter().any(|(_, t)| *t == child) {
            out.push((FAMILY.to_string(), child));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_test_read_hoist.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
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
    fn the_read_moves_in_front_and_to_the_end_of_the_body() {
        let k = kids("s32 f(u8 *p, u8 *q) {\n    u8 c;\n\n    while (((c = *(p++)) != 0) && (c != ']'))\n    {\n        *(q++) = c;\n    }\n    return c;\n}\n");
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(
            k[0].contains("    c = *(p++);\n    while ((c != 0) && (c != ']'))\n    {\n        *(q++) = c;\n        c = *(p++);\n    }\n    return c;"),
            "{}",
            k[0]
        );
    }

    #[test]
    fn a_plain_assignment_test() {
        let k = kids("s32 f(s32 *p) {\n    s32 v;\n    s32 n;\n\n    n = 0;\n    while ((v = *p++)) {\n        n += v;\n    }\n    return n;\n}\n");
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("    v = *p++;\n    while (v) {\n        n += v;\n        v = *p++;\n    }"), "{}", k[0]);
    }

    #[test]
    fn other_shapes_are_left_alone() {
        // a continue in the body, no assignment, a do-while tail, a read that names the variable, an unbraced body
        assert!(kids("void f(u8 *p) {\n    u8 c;\n    while ((c = *p++) != 0) {\n        if (c == 1) continue;\n        g(c);\n    }\n}\n").is_empty());
        assert!(kids("void f(u8 *p) {\n    while (*p != 0) {\n        p++;\n    }\n}\n").is_empty());
        assert!(kids("void f(u8 *p) {\n    u8 c;\n    do {\n        p++;\n    } while ((c = *p) != 0);\n}\n").is_empty());
        assert!(kids("void f(s32 c) {\n    while ((c = c - 1) != 0) {\n        g(c);\n    }\n}\n").is_empty());
        assert!(kids("void f(u8 *p) {\n    u8 c;\n    while ((c = *p++) != 0)\n        g(c);\n}\n").is_empty());
    }
}
