//! A call statement with another call's result and a masked parameter among its arguments, split into three
//! statements: the inner call staged in a local first, then the parameter masked in place, then the call with both:
//! `f(a0, (a1 & 0xFFFF) | 0x10000, ..., g(a6) + 4);` becomes
//! `t = g(a6) + 4; a1 &= 0xFFFF; f(a0, a1 | 0x10000, ..., t);`.
//!
//! A seven-argument wrapper in an N64 game (KMC gcc 2.7.2 `-O2 -g`) had its `andi $s1,$s1,0xffff` in the entry block,
//! right after the copy of `$a1`, where m2c's one-line call puts it after the inner `jal` (60 -> 0 with this child).
//! Each half alone is no help: staging the inner call is neutral (60), and masking the parameter before the inner
//! call folds the copy into one `andi $sN,$a1` (365). Only the mask written after the inner call's statement keeps
//! the copy and the in-place `andi` apart (hypothesis: the call ends combine's reach, so the copy stays a copy) and
//! the scheduler still lifts the `andi` above the `jal`. So both edits go in one child; the other order is offered too.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "call_result_param_mask";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// Positions of whole-identifier occurrences of `word` in `text`.
fn occurrences(text: &[char], word: &[char]) -> Vec<usize> {
    let n = word.len();
    if n == 0 || text.len() < n {
        return vec![];
    }
    (0..=text.len() - n)
        .filter(|&i| {
            text[i..i + n] == *word
                && (i == 0 || !is_word(text[i - 1]))
                && (i + n == text.len() || !is_word(text[i + n]))
        })
        .collect()
}

/// The index of the bracket closing the one at `open`.
fn close_of(src: &[char], open: usize) -> Option<usize> {
    let (o, c) = match src[open] {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0i32;
    for (k, &ch) in src.iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// `(params_open, params_close, body_open, body_close)` of the definition of `name`.
fn definition(src: &[char], name: &[char]) -> Option<(usize, usize, usize, usize)> {
    for at in occurrences(src, name) {
        let mut j = at + name.len();
        while j < src.len() && src[j].is_whitespace() {
            j += 1;
        }
        if j >= src.len() || src[j] != '(' {
            continue;
        }
        let pc = close_of(src, j)?;
        let mut k = pc + 1;
        while k < src.len() && src[k].is_whitespace() {
            k += 1;
        }
        if k < src.len() && src[k] == '{' {
            return Some((j, pc, k, close_of(src, k)?));
        }
    }
    None
}

/// The parameter names of a prototype-style list.
fn params(list: &[char]) -> Vec<Vec<char>> {
    st(list)
        .split(',')
        .filter_map(|p| {
            let p = p.trim();
            let end = p.rfind(|c: char| is_word(c))? + 1;
            let start = p[..end].rfind(|c: char| !is_word(c)).map_or(0, |s| s + 1);
            let w = &p[start..end];
            (start > 0 && !w.chars().next()?.is_ascii_digit()).then(|| cs(w))
        })
        .collect()
}

/// Top-level argument spans `(start, end)` of the text between a call's parentheses.
fn split_args(src: &[char], open: usize, close: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut depth = 0i32;
    let mut start = open + 1;
    for k in open + 1..close {
        match src[k] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push((start, k));
                start = k + 1;
            }
            _ => {}
        }
    }
    out.push((start, close));
    out
}

fn trim(src: &[char], mut a: usize, mut b: usize) -> (usize, usize) {
    while a < b && src[a].is_whitespace() {
        a += 1;
    }
    while b > a && src[b - 1].is_whitespace() {
        b -= 1;
    }
    (a, b)
}

/// Whether `arg` is `ident(...)` with an optional `+ N` / `- N` tail and no assignment inside.
fn inner_call(arg: &[char]) -> bool {
    let n = arg.iter().take_while(|c| is_word(**c)).count();
    if n == 0 || arg[0].is_ascii_digit() {
        return false;
    }
    let mut j = n;
    while j < arg.len() && arg[j].is_whitespace() {
        j += 1;
    }
    if j >= arg.len() || arg[j] != '(' {
        return false;
    }
    let Some(close) = close_of(arg, j) else { return false };
    let inner = st(&arg[j..close]);
    if inner.contains("++") || inner.contains("--") || inner.replace("==", "").replace("!=", "").replace("<=", "").replace(">=", "").contains('=') {
        return false;
    }
    let tail = st(&arg[close + 1..]);
    let tail = tail.trim();
    if tail.is_empty() {
        return true;
    }
    let Some(rest) = tail.strip_prefix('+').or_else(|| tail.strip_prefix('-')) else { return false };
    let rest = rest.trim();
    !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric())
}

/// A `(P & MASK)` group inside `arg`: `(start, end, mask)` with `start..end` covering the parentheses.
fn masked_param(arg: &[char], p: &[char]) -> Option<(usize, usize, String)> {
    for (i, &c) in arg.iter().enumerate() {
        if c != '(' {
            continue;
        }
        let close = close_of(arg, i)?;
        let inside = st(&arg[i + 1..close]);
        let Some((lhs, rhs)) = inside.split_once('&') else { continue };
        let (lhs, rhs) = (lhs.trim(), rhs.trim());
        if cs(lhs) == p && !rhs.is_empty() && rhs.chars().all(|c| c.is_ascii_alphanumeric()) && rhs.starts_with(|c: char| c.is_ascii_digit()) {
            return Some((i, close + 1, rhs.to_string()));
        }
    }
    None
}

fn fresh(src: &[char]) -> String {
    let mut name = "t".to_string();
    while !occurrences(src, &cs(&name)).is_empty() {
        name.push('_');
    }
    name
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((po, pc, bo, bc)) = definition(source, name) else { return vec![] };
    let names = params(&source[po + 1..pc]);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    // Top-level statements of the body: `;`-ended text at brace depth 0 inside it.
    let mut depth = 0i32;
    let mut paren = 0i32;
    let mut start = bo + 1;
    let mut k = bo + 1;
    while k < bc {
        match source[k] {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    start = k + 1;
                }
            }
            '(' => paren += 1,
            ')' => paren -= 1,
            ';' if depth == 0 && paren == 0 => {
                let (s, e) = trim(source, start, k);
                start = k + 1;
                try_statement(source, name, &names, bo, s, e, &mut out);
            }
            _ => {}
        }
        k += 1;
    }
    out.truncate(8);
    out
}

/// Children for one statement `source[s..e]` (without its `;`).
fn try_statement(source: &[char], name: &[char], names: &[Vec<char>], bo: usize, s: usize, e: usize, out: &mut Vec<(Vec<char>, Vec<char>)>) {
    let stmt = &source[s..e];
    let n = stmt.iter().take_while(|c| is_word(**c)).count();
    if n == 0 || stmt[..n] == *name || ["return", "if", "while", "for", "switch", "do"].contains(&st(&stmt[..n]).as_str()) {
        return;
    }
    let mut j = s + n;
    while j < e && source[j].is_whitespace() {
        j += 1;
    }
    if j >= e || source[j] != '(' || close_of(source, j) != Some(e - 1) {
        return;
    }
    let args: Vec<(usize, usize)> = split_args(source, j, e - 1).into_iter().map(|(a, b)| trim(source, a, b)).collect();
    let Some(&(ca, cb)) = args.iter().rev().find(|&&(a, b)| inner_call(&source[a..b])) else { return };
    let body = &source[bo..];
    for p in names {
        // The parameter is used once in the whole body, in this statement's mask: masking it in place changes nothing else.
        if occurrences(body, p).len() != 1 {
            continue;
        }
        for &(a, b) in &args {
            if (a, b) == (ca, cb) {
                continue;
            }
            let Some((ms, me, mask)) = masked_param(&source[a..b], p) else { continue };
            let local = fresh(source);
            let line = source[..s].iter().rposition(|&c| c == '\n').map_or(0, |l| l + 1);
            let indent: String = if source[line..s].iter().all(|c| c.is_whitespace()) { st(&source[line..s]) } else { "    ".into() };
            let stage = format!("{local} = {};", st(&source[ca..cb]));
            let narrow = format!("{} &= {mask};", st(p));
            for (first, second) in [(&stage, &narrow), (&narrow, &stage)] {
                // Edits from the back so earlier offsets stay valid.
                let mut edits: Vec<(usize, usize, String)> = vec![
                    (ca, cb, local.clone()),
                    (a + ms, a + me, st(p)),
                    (s, s, format!("{first}\n{indent}{second}\n{indent}")),
                ];
                edits.sort_by(|x, y| y.0.cmp(&x.0));
                let mut child = source.to_vec();
                for (x, y, text) in edits {
                    child.splice(x..y, cs(&text));
                }
                // Declare the local first in the body (C89: before any statement).
                let after = child[bo + 1..].iter().position(|&c| c == '\n').map_or(bo + 1, |q| bo + 2 + q);
                child.splice(after..after, cs(&format!("    s32 {local};\n")));
                if child != source && !out.iter().any(|(_, c)| *c == child) {
                    out.push((cs(FAMILY), child));
                }
            }
        }
    }
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_result_param_mask.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn stages_the_inner_call_then_masks_the_parameter() {
        let src = "void f(s32 a0, s32 a1, u8 a2, s32 a6) {\n    h(a0, (a1 & 0xFFFF) | 0x10000, a2, g(a6) + 4);\n}\n";
        let out = run(src);
        assert_eq!(
            out[0],
            "void f(s32 a0, s32 a1, u8 a2, s32 a6) {\n    s32 t;\n    t = g(a6) + 4;\n    a1 &= 0xFFFF;\n    h(a0, a1 | 0x10000, a2, t);\n}\n"
        );
        assert!(out[1].contains("    a1 &= 0xFFFF;\n    t = g(a6) + 4;\n"), "{out:?}");
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn leaves_a_parameter_used_elsewhere_or_no_inner_call() {
        assert!(run("void f(s32 a0, s32 a1) {\n    h(a0, (a1 & 0xFF), g(a0));\n    k(a1);\n}\n").is_empty());
        assert!(run("void f(s32 a0, s32 a1) {\n    h(a0, (a1 & 0xFF), a0 + 4);\n}\n").is_empty());
    }
}
