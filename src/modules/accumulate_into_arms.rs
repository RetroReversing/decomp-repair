//! accumulate_into_arms: `if (c) { v = e1; } else { v = e2; } x = v + x;` written as `v = e1 + x;` / `v = e2 + x;` in
//! the arms, the accumulate dropped and the later reads of `x` reading `v`.
//!
//! Under SN GCC 2.8.1 (`-G0 -mips3 -O2`) a 34-instruction N64 leaf (a bowling game's score line) summed three byte
//! fields onto a parent's halfword in each arm and then added a fourth (`extra = var + extra;`). The target adds the
//! fourth inside each arm's sum: written that way the leaf went 25 -> 10, and with the two byte locals declared and
//! written in the same order (`commuted_operand_declaration_swap`) 10 -> 0. The fold changes which pseudo holds the
//! sum at the join, so the store and the call read `$v0`; no reordering of the split statement does that. Each child
//! is offered alone and combined with every `commuted_operand_declaration_swap` child of it, since the second step
//! only pays off after the first.
use super::commuted_operand_declaration_swap as swap;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "accumulate_into_arms",
    families: &["accumulate_into_arms"],
    needs: &["source", "name"],
    order: 161,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "accumulate_into_arms";
const LIMIT: usize = 8;
type Text = Vec<char>;

fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn ident(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(word) && !s.as_bytes()[0].is_ascii_digit()
}

/// The accumulated local and the arm value of `x = v + x;`, `x = x + v;` or `x += v;`.
fn accumulate(stmt: &str) -> Option<(String, String)> {
    let s = stmt.trim().strip_suffix(';')?.trim();
    if let Some((x, v)) = s.split_once("+=") {
        let (x, v) = (x.trim(), v.trim());
        return (ident(x) && ident(v) && x != v).then(|| (x.to_string(), v.to_string()));
    }
    let (x, rhs) = s.split_once('=')?;
    let x = x.trim();
    let (a, b) = rhs.split_once('+')?;
    let (a, b) = (a.trim(), b.trim());
    if !ident(x) || !ident(a) || !ident(b) || rhs.contains("==") {
        return None;
    }
    if b == x && a != x {
        Some((x.to_string(), a.to_string()))
    } else if a == x && b != x {
        Some((x.to_string(), b.to_string()))
    } else {
        None
    }
}

/// The index of the `{` matching the `}` at `close`.
fn opening(s: &[u8], close: usize) -> Option<usize> {
    let mut d = 0i32;
    for i in (0..=close).rev() {
        match s[i] {
            b'}' => d += 1,
            b'{' => {
                d -= 1;
                if d == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The index of the `}` matching the `{` at `open`.
fn closing(s: &[u8], open: usize) -> Option<usize> {
    let mut d = 0i32;
    for (i, &c) in s.iter().enumerate().skip(open) {
        match c {
            b'{' => d += 1,
            b'}' => {
                d -= 1;
                if d == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn last_non_ws(s: &[u8], end: usize) -> Option<usize> {
    (0..end).rev().find(|&i| !s[i].is_ascii_whitespace())
}

/// An arm `{ v = e; }`: the span of `e`.
fn arm(s: &str, open: usize, close: usize, v: &str) -> Option<(usize, usize)> {
    let inner = &s[open + 1..close];
    let t = inner.trim();
    if t.matches(';').count() != 1 || !t.ends_with(';') {
        return None;
    }
    let rest = t.strip_prefix(v)?.trim_start();
    let rest = rest.strip_prefix('=')?;
    if rest.starts_with('=') {
        return None;
    }
    let lead = inner.len() - inner.trim_start().len();
    let e_start = open + 1 + lead + (t.len() - rest.len());
    let e_end = open + 1 + lead + t.len() - 1;
    let e = s[e_start..e_end].trim();
    if e.is_empty() {
        return None;
    }
    let off = s[e_start..e_end].find(e)?;
    Some((e_start + off, e_start + off + e.len()))
}

fn has_word(s: &str, w: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while let Some(k) = s[i..].find(w) {
        let at = i + k;
        let end = at + w.len();
        if (at == 0 || !word(b[at - 1])) && (end == b.len() || !word(b[end])) {
            out.push(at);
        }
        i = at + 1;
    }
    out
}

/// Whether `w` is written in `s` (`w =`, `w +=`, `w++`, `++w`, `&w`).
fn written(s: &str, w: &str) -> bool {
    let b = s.as_bytes();
    has_word(s, w).into_iter().any(|at| {
        let after = s[at + w.len()..].trim_start();
        let before = s[..at].trim_end();
        (after.starts_with('=') && !after.starts_with("=="))
            || ["+=", "-=", "*=", "/=", "|=", "&=", "^=", "<<=", ">>=", "++", "--"].iter().any(|o| after.starts_with(o))
            || before.ends_with("++")
            || before.ends_with("--")
            || (before.ends_with('&') && !before.ends_with("&&"))
            || at > 0 && b[at - 1] == b'.'
    })
}

fn folds(src: &str, name: &str) -> Vec<(String, String)> {
    let s = src.as_bytes();
    let Some(def) = has_word(src, name).into_iter().find(|&at| {
        let after = src[at + name.len()..].trim_start();
        after.starts_with('(') && {
            let p = at + name.len() + (src[at + name.len()..].len() - after.len());
            let mut d = 0;
            let mut q = p;
            while q < s.len() {
                if s[q] == b'(' {
                    d += 1
                } else if s[q] == b')' {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                q += 1;
            }
            src[q + 1..].trim_start().starts_with('{')
        }
    }) else {
        return vec![];
    };
    let Some(open) = src[def..].find('{').map(|k| def + k) else { return vec![] };
    let Some(end) = closing(s, open) else { return vec![] };
    let mut out = vec![];
    // Every line of the body is a candidate accumulate.
    let mut line_start = open + 1;
    while line_start < end {
        let line_end = src[line_start..end].find('\n').map_or(end, |k| line_start + k + 1);
        let line = &src[line_start..line_end];
        if let Some((x, v)) = accumulate(line) {
            if let Some(child) = fold_at(src, line_start, line_end, end, &x, &v) {
                out.push(child);
            }
            if let Some(child) = fold_self(src, line_start, line_end, end, &x, &v) {
                out.push(child);
            }
        }
        line_start = line_end;
    }
    out
}

/// The two arms `{ v = e1; } else { v = e2; }` that end just before `ls`: the spans of `e1` and `e2`.
fn arms(src: &str, ls: usize, v: &str) -> Option<((usize, usize), (usize, usize))> {
    let s = src.as_bytes();
    let else_close = last_non_ws(s, ls)?;
    if s[else_close] != b'}' {
        return None;
    }
    let else_open = opening(s, else_close)?;
    let before_else = src[..else_open].trim_end();
    let before_else = before_else.strip_suffix("else")?;
    if before_else.as_bytes().last().is_some_and(|&c| word(c)) {
        return None;
    }
    let then_close = last_non_ws(s, before_else.len())?;
    if s[then_close] != b'}' {
        return None;
    }
    let then_open = opening(s, then_close)?;
    // The then block follows `if (...)`.
    let head = src[..then_open].trim_end();
    if !head.ends_with(')') {
        return None;
    }
    let mut d = 0;
    let mut i = head.len();
    while i > 0 {
        i -= 1;
        match s[i] {
            b')' => d += 1,
            b'(' => {
                d -= 1;
                if d == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    if !src[..i].trim_end().ends_with("if") {
        return None;
    }
    Some((arm(src, then_open, then_close, v)?, arm(src, else_open, else_close, v)?))
}

fn term(e: &str, x: &str) -> String {
    let mut depth = 0i32;
    let low = e.chars().any(|c| {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        depth == 0 && "?:,|&^<>=".contains(c)
    });
    if low {
        format!("({e}) + {x}")
    } else {
        format!("{e} + {x}")
    }
}

/// `x += w;` after arms that assign `x`: `w` added in each arm.
fn fold_self(src: &str, ls: usize, le: usize, end: usize, x: &str, w: &str) -> Option<(String, String)> {
    let (a1, a2) = arms(src, ls, x)?;
    let _ = end;
    let used = format!("{} {} {w}", &src[a1.0..a1.1], &src[a2.0..a2.1]);
    Some((format!(
        "{}{}{}{}{}{}",
        &src[..a1.0],
        term(&src[a1.0..a1.1], w),
        &src[a1.1..a2.0],
        term(&src[a2.0..a2.1], w),
        &src[a2.1..ls],
        &src[le..]
    ), used))
}

/// `x = v + x;` after arms that assign `v`: `x` added in each arm, later reads of `x` read `v`.
fn fold_at(src: &str, ls: usize, le: usize, end: usize, x: &str, v: &str) -> Option<(String, String)> {
    let (a1, a2) = arms(src, ls, v)?;
    let used = format!("{} {} {x}", &src[a1.0..a1.1], &src[a2.0..a2.1]);
    let rest = &src[le..end];
    if written(rest, x) || written(rest, v) || has_word(rest, x).is_empty() {
        return None;
    }
    let mut child = String::with_capacity(src.len() + 16);
    child.push_str(&src[..a1.0]);
    child.push_str(&term(&src[a1.0..a1.1], x));
    child.push_str(&src[a1.1..a2.0]);
    child.push_str(&term(&src[a2.0..a2.1], x));
    child.push_str(&src[a2.1..ls]);
    let mut tail = String::new();
    let mut at = 0;
    for k in has_word(rest, x) {
        tail.push_str(&rest[at..k]);
        tail.push_str(v);
        at = k + x.len();
    }
    tail.push_str(&rest[at..]);
    child.push_str(&tail);
    child.push_str(&src[end..]);
    Some((child, used))
}

/// The fold with two same-typed locals its arms read declared the other way round (global.c's priority tie).
fn declaration_swaps(child: &[char], name: &str, used: &str) -> Vec<Text> {
    let words: Vec<&str> = used.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).collect();
    let Some((start, end)) = swap::body(child, name) else { return vec![] };
    let decls = swap::declarations(child, start, end);
    let mut out = vec![];
    for (i, d1) in decls.iter().enumerate() {
        for d2 in &decls[i + 1..] {
            if d1.ty != d2.ty || !words.contains(&d1.name.as_str()) || !words.contains(&d2.name.as_str()) {
                continue;
            }
            let mut c: Text = child[..d1.line.0].to_vec();
            c.extend_from_slice(&child[d2.line.0..d2.line.1]);
            c.extend_from_slice(&child[d1.line.1..d2.line.0]);
            c.extend_from_slice(&child[d1.line.0..d1.line.1]);
            c.extend_from_slice(&child[d2.line.1..]);
            out.push(c);
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let mut found: Vec<(Text, Text)> = vec![];
    for (child, used) in folds(&src, &fname) {
        let child = cs(&child);
        let mut combined = swap::variants(&child, name);
        combined.extend(declaration_swaps(&child, &fname, &used).into_iter().map(|c| (vec![], c)));
        if found.iter().all(|(_, c)| *c != child) {
            found.push((cs(FAMILY), child));
        }
        for (_, c) in combined {
            if found.len() >= LIMIT {
                break;
            }
            if found.iter().all(|(_, d)| *d != c) {
                found.push((cs(FAMILY), c));
            }
        }
        if found.len() >= LIMIT {
            break;
        }
    }
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "accumulate_into_arms.variants" => {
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

    const SRC: &str = "void f(u8 *p, s16 *q) {\n    s32 v;\n    s32 b;\n    s32 a;\n    s32 c;\n\n    a = p[0xF];\n    b = p[0x10];\n    c = p[0x11];\n    if (q != NULL) {\n        v = *q + b + a;\n    } else {\n        v = b + a;\n    }\n    c = v + c;\n    *q = (s16)c;\n    g((s16)c);\n}\n";

    #[test]
    fn folds_accumulate_into_both_arms() {
        let out = run(SRC);
        let alone = &out[0];
        assert!(alone.contains("v = *q + b + a + c;"));
        assert!(alone.contains("v = b + a + c;"));
        assert!(!alone.contains("c = v + c;"));
        assert!(alone.contains("*q = (s16)v;\n    g((s16)v);"));
        // Combined with the declaration and operand swap, as one child.
        assert!(out.iter().any(|c| c.contains("    s32 a;\n    s32 b;\n") && c.contains("v = *q + a + b + c;") && c.contains("v = a + b + c;")));
        // The fold with only the declarations swapped (the bowling leaf's 25 -> 0 child).
        assert!(out.iter().any(|c| c.contains("    s32 a;\n    s32 b;\n") && c.contains("v = *q + b + a + c;")));
        // Parentheses only for a low-precedence top-level operator, not a macro's comma.
        let m = run(&SRC.replace("v = *q + b + a;", "v = F(q, 4) + b + a;"));
        assert!(m[0].contains("v = F(q, 4) + b + a + c;"));
    }

    #[test]
    fn folds_self_accumulate_into_both_arms() {
        let src = SRC.replace("    c = v + c;\n    *q = (s16)c;\n    g((s16)c);", "    v += c;\n    *q = (s16)v;\n    g((s16)v);");
        let out = run(&src);
        assert!(out[0].contains("v = *q + b + a + c;") && out[0].contains("v = b + a + c;") && !out[0].contains("v += c;"));
    }

    #[test]
    fn leaves_later_writes_and_other_shapes_alone() {
        assert!(run(&SRC.replace("    *q = (s16)c;\n", "    c++;\n")).is_empty());
        assert!(run(&SRC.replace("    } else {\n        v = b + a;\n    }\n", "    }\n")).is_empty());
        assert!(run(&SRC.replace("v = b + a;", "v = b; a++;")).is_empty());
    }
}
