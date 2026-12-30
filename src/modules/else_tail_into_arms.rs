//! else_tail_into_arms.py: the statements after a two-arm `if`/`else` whose arms end with the same call, written at
//! the end of both arms. `variants` returns `None` ("keep the Python") only when an edit would start at line 0 (Python
//! would pass a negative offset).
//!
//! Also the statements after an `if`/`else if` chain whose last `else` only returns, where they end by returning too:
//! written at the end of every other arm. No arm may leave by itself, so each path runs what it ran.
//!
//! ```c
//! if (a) { p(); } else if (b) { q(); } else { return 0; }      ->    if (a) { p(); r(); return 1; }
//! r(); return 1;                                                      else if (b) { q(); r(); return 1; }
//!                                                                     else { return 0; }
//! ```
//!
//! GCC 2.7.2 then puts the early `return` where the target has it, after the shared copy it merged the arms into. Case:
//! a 144-instruction KMC `-O2` state step, 730 -> 0.
use super::csource::splitlines_keep;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, find_text, lstrip, re, rstrip, slice, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "else_tail_into_arms";
const LIMIT: usize = 6;
const MAX_TAIL_LINES: usize = 40;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `_open_of(clean, closing)`.
fn open_of(clean: &[char], closing: usize) -> Option<usize> {
    let mut depth = 0i64;
    for pos in (0..=closing.min(clean.len().saturating_sub(1))).rev() {
        match clean[pos] {
            '}' => depth += 1,
            '{' => {
                depth -= 1;
                if depth == 0 {
                    return Some(pos);
                }
            }
            _ => {}
        }
    }
    None
}

/// `_block_end(clean, start, limit)`.
fn block_end(clean: &[char], start: usize, limit: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (k, &c) in slice(clean, start, limit).iter().enumerate() {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            if depth == 0 {
                return Some(start + k);
            }
            depth -= 1;
        }
    }
    None
}

/// `_last_statement(arm)`.
fn last_statement(arm: &[char]) -> Option<Text> {
    let text = rstrip(arm);
    if text.last() != Some(&';') {
        return None;
    }
    let (mut depth, mut start) = (0i64, 0usize);
    for (pos, &c) in text[..text.len() - 1].iter().enumerate() {
        if c == '(' || c == '{' {
            depth += 1;
        } else if c == ')' || c == '}' {
            depth -= 1;
        } else if c == ';' && depth == 0 {
            start = pos + 1;
        }
    }
    if let Some(r) = text.iter().rposition(|&c| c == '}') {
        if r > start {
            start = r + 1;
        }
    }
    Some(strip(&text[start..]).to_vec())
}

/// `_indent(text, extra)`.
fn indent(text: &[char], extra: &str) -> Text {
    let mut out = vec![];
    for line in splitlines_keep(text) {
        if !strip(line).is_empty() {
            out.extend(cs(extra));
        }
        out.extend_from_slice(line);
    }
    out
}

fn rfind_nl(t: &[char], end: usize) -> usize {
    t[..end].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

/// Whether the arm that opens at `then_open` is the first arm of an `if` standing by itself. After `else if`, an earlier
/// arm would lose the statements below; as the unbraced body of a loop or of another `if`, they are not part of it.
fn heads_its_own_statement(clean: &[char], then_open: usize) -> bool {
    let head = rstrip(&clean[..then_open]);
    if head.last() != Some(&')') {
        return false;
    }
    let mut depth = 0i64;
    let Some(paren) = (0..head.len()).rev().find(|&i| {
        depth += i64::from(head[i] == ')') - i64::from(head[i] == '(');
        depth == 0
    }) else {
        return false;
    };
    let keyword = rstrip(&clean[..paren]);
    let Some(before) = keyword.strip_suffix(&['i', 'f']) else { return false };
    matches!(rstrip(before).last(), Some(';' | '{' | '}'))
}

/// `_children(source, name)`: `None` to keep the Python.
fn children(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let mut result: Vec<(String, Text)> = vec![];
    let else_re = re(r"\belse\s*\{");
    let ident = IDENT;
    let call = re(&format!(r"{ident}\s*\("));
    let bad_tail = re(&format!(r"(?m)^\s*{ident}\s*:(?!:)|\b(?:case|default|goto|return)\b"));
    let decl_tail = re(&format!(r"(?m)^\s*(?:const\s+)?(?:struct\s+)?{ident}\s+\**\s*{ident}\s*(?:\[[^\]]*\])?\s*;"));
    let _ = escape;
    for hit in else_re.find_all(slice(clean, part.opening + 1, part.end)) {
        let else_open = part.opening + 1 + hit[1].unwrap() - 1;
        let Some(else_close) = close(clean, else_open, '{', '}') else { continue };
        let before = rstrip(&clean[..part.opening + 1 + hit[0].unwrap()]);
        if before.last() != Some(&'}') {
            continue;
        }
        let then_close = before.len() - 1;
        let Some(then_open) = open_of(clean, then_close) else { continue };
        if then_open <= part.opening {
            continue;
        }
        if !heads_its_own_statement(clean, then_open) {
            continue;
        }
        let then_arm = &clean[then_open + 1..then_close];
        let else_arm = slice(clean, else_open + 1, else_close - 1);
        let (last_then, last_else) = (last_statement(then_arm), last_statement(else_arm));
        let Some(last_then) = last_then else { continue };
        if last_then.is_empty() || Some(&last_then) != last_else.as_ref() || call.match_at(&last_then, 0).is_none() {
            continue;
        }
        let Some(end) = block_end(clean, else_close, part.end) else { continue };
        let tail = slice(clean, else_close, end);
        if strip(tail).is_empty() || !matches!(rstrip(tail).last(), Some(';') | Some('}')) {
            continue;
        }
        if tail.iter().filter(|&&c| c == '\n').count() > MAX_TAIL_LINES || bad_tail.search(tail, 0).is_some() || decl_tail.search(tail, 0).is_some() {
            continue;
        }
        let original = slice(source, else_close, end);
        let (mut a, mut b) = (0, original.len());
        while a < b && original[a] == '\n' {
            a += 1;
        }
        while b > a && original[b - 1] == '\n' {
            b -= 1;
        }
        let lines = &original[a..b];
        if strip(lines).is_empty() {
            continue;
        }
        let mut arm_tail: Text = vec!['\n'];
        arm_tail.extend(rstrip(&indent(lines, "  ")));
        let then_ws = &source[rfind_nl(source, then_close)..then_close];
        let else_ws = &source[rfind_nl(source, else_close - 1)..else_close - 1];
        if !strip(then_ws).is_empty() || !strip(else_ws).is_empty() {
            continue;
        }
        let line_start = rfind_nl(source, then_close);
        let else_line = rfind_nl(source, else_close - 1);
        if line_start == 0 || else_line == 0 {
            return None;
        }
        let last = if original.contains(&'\n') {
            let mut r = vec!['\n'];
            r.extend_from_slice(&source[rfind_nl(source, end)..end]);
            r
        } else {
            vec![]
        };
        let edits: Vec<Edit> = vec![
            (line_start - 1, line_start - 1, arm_tail.clone()),
            (else_line - 1, else_line - 1, arm_tail.clone()),
            (else_close, end, last),
        ];
        result.push((FAMILY.into(), edit(source, &edits)));
        if result.len() >= LIMIT {
            break;
        }
    }
    let _ = find_text;
    Some(result)
}

/// The tail after a chain whose last `else` returns, at the end of every other arm.
fn past_returning_else(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    let leaves = re(r"(?:^|[;{}])\s*(?:return\b[^;{}]*|goto\s+[A-Za-z_]\w*)\s*;\s*$");
    let bad_tail = re(&format!(r"(?m)^\s*{IDENT}\s*:(?!:)|\b(?:case|default|goto)\b"));
    let decl_tail = re(&format!(r"(?m)^\s*(?:const\s+)?(?:struct\s+)?(?!return\b){IDENT}\s+\**\s*{IDENT}\s*(?:\[[^\]]*\])?\s*(?:=[^;]*)?;"));
    let mut out = vec![];
    for hit in re(r"\belse\s*\{\s*return\b[^;{}]*;\s*\}").find_all(body) {
        let (at, after) = (part.opening + 1 + hit[0].unwrap(), part.opening + 1 + hit[1].unwrap());
        // the closing braces of the arms before it, the nearest first
        let (mut arms, mut else_at) = (vec![], at);
        loop {
            let before = rstrip(&clean[..else_at]);
            if before.last() != Some(&'}') {
                break;
            }
            let shut = before.len() - 1;
            let Some(open) = open_of(clean, shut) else { break };
            let head = rstrip(&clean[..open]);
            if head.last() != Some(&')') {
                break;
            }
            let mut depth = 0i64;
            let Some(paren) = (0..head.len()).rev().find(|&i| {
                depth += i64::from(head[i] == ')') - i64::from(head[i] == '(');
                depth == 0
            }) else {
                break;
            };
            let keyword = rstrip(&clean[..paren]);
            if !keyword.ends_with(&['i', 'f']) {
                break;
            }
            arms.push((open, shut));
            let earlier = rstrip(&keyword[..keyword.len() - 2]);
            if !earlier.ends_with(&['e', 'l', 's', 'e']) {
                // the head of the chain
                let Some(end) = block_end(clean, after, part.end) else { break };
                let tail = slice(clean, after, end);
                if leaves.search(tail, 0).is_none()
                    || bad_tail.search(tail, 0).is_some()
                    || decl_tail.search(tail, 0).is_some()
                    || tail.iter().filter(|&&c| c == '\n').count() > MAX_TAIL_LINES
                    || arms.iter().any(|&(o, s)| leaves.search(&clean[o..s], 0).is_some())
                {
                    break;
                }
                let original = slice(source, after, end);
                let (mut a, mut b) = (0, original.len());
                while a < b && original[a] == '\n' {
                    a += 1;
                }
                while b > a && original[b - 1].is_whitespace() {
                    b -= 1;
                }
                let mut copy: Text = vec!['\n'];
                copy.extend(rstrip(&indent(&original[a..b], "    ")));
                let mut edits: Vec<Edit> = vec![];
                for &(_, shut) in arms.iter().rev() {
                    let line = rstrip(&source[..shut]).len();
                    edits.push((line, line, copy.clone()));
                }
                // the closing brace of the block keeps its line
                edits.push((after, after + rfind_nl(original, original.len()).saturating_sub(1), vec![]));
                out.push((FAMILY.to_string(), edit(source, &edits)));
                break;
            }
            else_at = earlier.len() - 4;
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

/// `variants(source, name, header='')`: `None` to keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut out = children(source, name)?;
    if out.len() > 1 {
        let mut combined = source.to_vec();
        for _ in 0..LIMIT {
            let step = children(&combined, name)?;
            if step.is_empty() {
                break;
            }
            combined = step[0].1.clone();
        }
        if !out.iter().any(|(_, t)| *t == combined) {
            out.push((FAMILY.into(), combined));
        }
    }
    out.extend(past_returning_else(source, name));
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "else_tail_into_arms.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod returning_else_tests {
    use super::*;

    const SOURCE: &str = "s32 f(s32 a) {\n    if (a == 1) {\n        p();\n    } else if (a == 2) {\n        q();\n    } else {\n        return 0;\n    }\n\n    r = 7;\n    s();\n    return 1;\n}\n";

    fn made(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).unwrap().iter().map(|x| x.1.iter().collect()).collect()
    }

    #[test]
    fn the_tail_ends_every_arm_that_reaches_it() {
        assert_eq!(made(SOURCE), ["s32 f(s32 a) {\n    if (a == 1) {\n        p();\n        r = 7;\n        s();\n        return 1;\n    } else if (a == 2) {\n        q();\n        r = 7;\n        s();\n        return 1;\n    } else {\n        return 0;\n    }\n}\n"]);
    }

    #[test]
    fn an_arm_that_leaves_or_a_tail_that_runs_on_is_left_alone() {
        assert!(made(&SOURCE.replace("q();", "return 2;")).is_empty());
        assert!(made(&SOURCE.replace("    return 1;\n", "")).is_empty());
        assert!(made(&SOURCE.replace("return 0;", "t();")).is_empty());
        assert!(made(&SOURCE.replace("    r = 7;", "done:\n    r = 7;")).is_empty());
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    fn kids(src: &str) -> usize {
        children(&cs(src), &cs("f")).unwrap().len()
    }

    #[test]
    fn the_tail_stays_below_a_chain_or_an_unbraced_loop() {
        let src = "void f(int a, int b) {\n    if (a) {\n        p();\n        g();\n    } else {\n        q();\n        g();\n    }\n    r();\n}\n";
        assert_eq!(kids(src), 1);
        // The first arm of the chain would no longer reach `r()`.
        assert_eq!(kids(&src.replace("    if (a) {", "    if (b) {\n        s();\n    } else if (a) {")), 0);
        // `r()` would run on every pass.
        assert_eq!(kids(&src.replace("if (a)", "while (b--) if (a)")), 0);
    }
}
