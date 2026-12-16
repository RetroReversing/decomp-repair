//! ido_countdown_for_lines: m2c's guarded count-down `do { } while (--n != 0)` written as the `for` loop it was, with the
//! body on lines of its own; and a one-line `for` with a step split onto lines the same way.
//!
//! ```text
//! if (n != 0) {                         for (; n != 0; n--)
//!     do {                              {
//!         *p++ = 0;               ->        *p++ = 0;
//!     } while (--n != 0);               }
//! }
//! ```
//!
//! Why (IDO 5.3 `-O1 -mips1 -G 0`, a 288-instruction N64 video setup that clears the frame buffer with a pointer and a
//! count on the stack; 15 -> 7, then `spill_declaration_order` 7 -> 0): both shapes give ugen the same instructions in
//! the same order (`lw p; sh; lw p; addu; sw p; lw n; addu; sw n; bne`), but a `for` puts its step's `.loc` back on the
//! header's line after the body's later lines. as1 schedules that block differently when the line number goes back
//! (measured by hand-editing the `.s`: `.loc 2 1` between the two stores gives the target, `.loc 2 41` or `.loc 2 99`
//! does not): the count's store stays before the `bnez` and the pointer's store fills its delay slot, where the
//! do-while (and a `for` written on one line, which never changes line) has the two stores the other way round. The
//! rule is a hypothesis about as1, which has no source to read; the measurements are on one function.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_countdown_for_lines";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 182,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(ident) && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The index of the bracket that closes the one at `open` (`(`/`{`), skipping strings and character literals.
fn close_of(s: &str, open: usize) -> Option<usize> {
    let (o, c) = match s[open..].chars().next()? {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, ch) in s[open..].char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(open + i);
            }
        }
    }
    None
}

/// The `(` that matches the `)` at `close`.
fn opener_paren(s: &str, close: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in s[..=close].char_indices().rev() {
        match c {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn words(s: &str, word: &str) -> Vec<usize> {
    let b = s.as_bytes();
    s.match_indices(word)
        .map(|(i, _)| i)
        .filter(|&i| (i == 0 || !ident(b[i - 1] as char)) && b.get(i + word.len()).is_none_or(|c| !ident(*c as char)))
        .collect()
}

/// Strip parentheses around the whole of `s`.
fn unwrap_parens(mut s: &str) -> &str {
    while s.starts_with('(') && close_of(s, 0) == Some(s.len() - 1) {
        s = &s[1..s.len() - 1];
    }
    s
}

/// The counter of a count-down test: `--n != 0`, `(--n) != 0`, `0 != --n` or plain `--n` (whitespace removed).
fn countdown(test: &str) -> Option<String> {
    let t = unwrap_parens(test);
    let dec = if let Some(x) = t.strip_suffix("!=0") {
        x
    } else if let Some(x) = t.strip_prefix("0!=") {
        x
    } else {
        t
    };
    let n = unwrap_parens(dec).strip_prefix("--")?;
    let n = unwrap_parens(n);
    is_name(n).then(|| n.to_string())
}

/// The indentation of the line that holds byte `at`.
fn indent_at(s: &str, at: usize) -> String {
    let start = s[..at].rfind('\n').map(|k| k + 1).unwrap_or(0);
    s[start..].chars().take_while(|c| *c == ' ' || *c == '\t').collect()
}

/// A loop body on lines of its own, one level in from `indent`.
fn body_lines(body: &str, indent: &str) -> String {
    let inner = format!("{indent}  ");
    let mut out = String::new();
    for line in body.trim_matches(|c: char| c == '\n' || c == '\r').lines() {
        if line.trim().is_empty() {
            continue;
        }
        if body.contains('\n') {
            out.push_str(line.trim_end());
        } else {
            out.push_str(&inner);
            out.push_str(line.trim());
        }
        out.push('\n');
    }
    out
}

/// The function's own body: the `{`..`}` after `name(...)`.
fn function_span(src: &str, fname: &str) -> Option<(usize, usize)> {
    words(src, fname).into_iter().find_map(|at| {
        let after = src[at + fname.len()..].trim_start();
        let paren = src.len() - after.len();
        if !after.starts_with('(') {
            return None;
        }
        let close = close_of(src, paren)?;
        let rest = src[close + 1..].trim_start();
        let open = src.len() - rest.len();
        if !rest.starts_with('{') {
            return None;
        }
        Some((open, close_of(src, open)?))
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let Some((open, end)) = function_span(&src, &fname) else { return vec![] };
    let mut out: Vec<(String, Vec<char>)> = vec![];
    let mut push = |child: String, out: &mut Vec<(String, Vec<char>)>| {
        let child = cs(&child);
        if child != source && !out.iter().any(|(_, c)| *c == child) {
            out.push((FAMILY.to_string(), child));
        }
    };
    // 1. `if (n) { do { BODY } while (--n != 0); }` -> `for (; n != 0; n--)` on lines of its own.
    for at in words(&src[open..end], "do").into_iter().map(|i| i + open) {
        let after = src[at + 2..].trim_start();
        let lbrace = src.len() - after.len();
        if !after.starts_with('{') {
            continue;
        }
        let Some(rbrace) = close_of(&src, lbrace) else { continue };
        let tail = src[rbrace + 1..].trim_start();
        let Some(rest) = tail.strip_prefix("while") else { continue };
        let rest_t = rest.trim_start();
        if !rest_t.starts_with('(') {
            continue;
        }
        let tparen = src.len() - rest_t.len();
        let Some(tclose) = close_of(&src, tparen) else { continue };
        let Some(semi) = src[tclose + 1..].trim_start().strip_prefix(';').map(|r| src.len() - r.len() - 1) else { continue };
        let Some(n) = countdown(&squash(&src[tparen..=tclose])) else { continue };
        // The guard block holds the loop and nothing else.
        let before = src[..at].trim_end();
        if !before.ends_with('{') {
            continue;
        }
        let guard_open = before.len() - 1;
        let Some(guard_close) = close_of(&src, guard_open) else { continue };
        if !src[semi + 1..guard_close].trim().is_empty() {
            continue;
        }
        if src[guard_close + 1..].trim_start().starts_with("else") && !src[guard_close + 1..].trim_start()[4..].starts_with(ident) {
            continue;
        }
        let head = src[..guard_open].trim_end();
        let Some(cond_close) = head.len().checked_sub(1).filter(|&k| head.ends_with(')')) else { continue };
        let Some(cond_open) = opener_paren(&src, cond_close) else { continue };
        let if_kw = src[..cond_open].trim_end();
        if !if_kw.ends_with("if") || if_kw[..if_kw.len() - 2].ends_with(ident) {
            continue;
        }
        let if_at = if_kw.len() - 2;
        let cond = squash(unwrap_parens(&squash(&src[cond_open + 1..cond_close])));
        if cond != n && cond != format!("{n}!=0") && cond != format!("0!={n}") {
            continue;
        }
        let indent = indent_at(&src, if_at);
        let body = body_lines(&src[lbrace + 1..rbrace], &indent);
        let mut child = src.clone();
        child.replace_range(if_at..guard_close + 1, &format!("for (; {n} != 0; {n}--)\n{indent}{{\n{body}{indent}}}"));
        push(child, &mut out);
        if out.len() >= LIMIT {
            return out;
        }
    }
    // 2. A `for` with a step whose body sits on the header's line: the body on lines of its own.
    for at in words(&src[open..end], "for").into_iter().map(|i| i + open) {
        let after = src[at + 3..].trim_start();
        let hparen = src.len() - after.len();
        if !after.starts_with('(') {
            continue;
        }
        let Some(hclose) = close_of(&src, hparen) else { continue };
        let header = &src[hparen + 1..hclose];
        let parts: Vec<&str> = header.split(';').collect();
        if parts.len() != 3 || parts[2].trim().is_empty() || header.contains('\n') {
            continue;
        }
        let rest = src[hclose + 1..].trim_start_matches([' ', '\t']);
        if !rest.starts_with('{') {
            continue;
        }
        let lbrace = src.len() - rest.len();
        let Some(rbrace) = close_of(&src, lbrace) else { continue };
        let body = &src[lbrace + 1..rbrace];
        if body.contains('\n') || body.trim().is_empty() || body.contains('{') {
            continue;
        }
        let indent = indent_at(&src, at);
        let mut child = src.clone();
        child.replace_range(
            at..rbrace + 1,
            &format!("for ({})\n{indent}{{\n{indent}  {}\n{indent}}}", header.trim(), body.trim()),
        );
        push(child, &mut out);
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_countdown_for_lines.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn writes_the_guarded_countdown_as_a_for_on_its_own_lines() {
        // The frame-buffer clear of the IDO 5.3 -O1 function in the module's docstring, as m2c and the saved best had it.
        let src = "void f(void)\n{\n  s16 *sp18;\n  s32 sp1C;\n  sp18 = &D;\n  sp1C = W * H;\n  if (sp1C != 0) {\n    do\n    {\n      *(sp18++) = 0;\n    }\n    while ((--sp1C) != 0);\n  }\n  g(0x42);\n}\n";
        let res = run(src);
        assert_eq!(res.len(), 1, "{res:?}");
        assert!(
            res[0].contains("  for (; sp1C != 0; sp1C--)\n  {\n      *(sp18++) = 0;\n  }\n  g(0x42);"),
            "{}",
            res[0]
        );
        assert!(!res[0].contains("do"), "{}", res[0]);
    }

    #[test]
    fn puts_a_one_line_body_on_a_line_of_its_own() {
        let res = run("void f(void) {\n    if (n) { do { *p++ = 0; } while (--n); }\n}\n");
        assert_eq!(res.len(), 1, "{res:?}");
        assert_eq!(res[0], "void f(void) {\n    for (; n != 0; n--)\n    {\n      *p++ = 0;\n    }\n}\n");
        let res = run("void f(void) {\n  for (; n != 0; n--) { *p++ = 0; }\n}\n");
        assert_eq!(res, vec!["void f(void) {\n  for (; n != 0; n--)\n  {\n    *p++ = 0;\n  }\n}\n".to_string()]);
    }

    #[test]
    fn leaves_other_guards_and_loops_alone() {
        // The guard tests another value, holds more than the loop, or has an else; the loop counts up or by another test.
        assert!(run("void f(void) {\n if (m != 0) { do { g(); } while (--n != 0); }\n}\n").is_empty());
        assert!(run("void f(void) {\n if (n != 0) { do { g(); } while (--n != 0); h(); }\n}\n").is_empty());
        assert!(run("void f(void) {\n if (n != 0) { do { g(); } while (--n != 0); } else { h(); }\n}\n").is_empty());
        assert!(run("void f(void) {\n if (n != 0) { do { g(); } while (++n != 0); }\n}\n").is_empty());
        assert!(run("void f(void) {\n if (n > 0) { do { g(); } while (--n > 0); }\n}\n").is_empty());
        // A `for` already on lines of its own, or with no step, is not rewritten.
        assert!(run("void f(void) {\n for (; n != 0; n--)\n {\n  g();\n }\n}\n").is_empty());
        assert!(run("void f(void) {\n for (; n != 0;) { g(); }\n}\n").is_empty());
    }
}
