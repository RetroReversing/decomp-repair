//! Rust-only repair: a call statement whose result is thrown away, written just before another call that takes
//! call results as arguments, folded into that call's argument list. m2c writes a printf-style call whose arguments
//! are several calls as `f(x);` followed by `h(a, b, f(x), g(), s, g());` when it cannot tell which call result went
//! to which argument: the discarded `f(x);` was really an argument, and one of the arguments it guessed (here the first
//! `g()`) is not in the target at all.
//!
//! IDO 5.3 `-O1` (one function, read from the output; IDO's source is not public): a 120-instruction N64 file loader
//! calls `func_80074888` three times in a row and then `func_8007E4A4` once, the second and third results kept in
//! `$s2`/`$s1` and the last in `$s0` for one logging call `h(D_a, D_b, f(x), f(x), sp3C, g())`. The draft's discarded
//! `f(x);` and its two `g()` arguments compiled to one call too many in the wrong order (250); dropping the statement
//! alone was 450 and adding another `g()` 450. The statement written in place of the first `g()` matched (250 -> 0).
//!
//! Children, for each discarded call statement whose next statement in the same block is a call with call-expression
//! arguments: the discarded call written in place of each such argument, and inserted before each of them (the
//! argument kept). The statement itself is removed in every child; at most `LIMIT` children per function.
//! A call to a function the source declares `void` is left alone. The children are leads for the judge: a replaced
//! argument's call is dropped, so a child is not equivalent to its parent.

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "discarded_call_argument_fold";
const LIMIT: usize = 12;
const NOT_CALLS: [&str; 9] = ["if", "while", "for", "switch", "return", "sizeof", "do", "else", "M2C_FIELD"];

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 435,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The index just past the `)` that closes the `(` at `open`, or `None` when it is not closed before `end`.
fn closing(t: &[u8], open: usize, end: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in t.iter().enumerate().take(end).skip(open) {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
                if depth < 0 {
                    return None;
                }
            }
            _ => {}
        }
    }
    None
}

/// `(start, end)` of `t[a..b]` with the surrounding whitespace dropped.
fn trimmed(t: &[u8], mut a: usize, mut b: usize) -> (usize, usize) {
    while a < b && t[a].is_ascii_whitespace() {
        a += 1;
    }
    while b > a && t[b - 1].is_ascii_whitespace() {
        b -= 1;
    }
    (a, b)
}

/// When `t[a..b]` is exactly one call `name(...)` (optionally behind casts such as `(s32)`), the index of its `(`.
fn whole_call(t: &[u8], a: usize, b: usize) -> Option<usize> {
    let mut at = a;
    // Leading casts: `(T)` or `(T *)`, nothing but words, spaces and stars inside.
    while at < b && t[at] == b'(' {
        let close = closing(t, at, b)?;
        if !t[at + 1..close - 1].iter().all(|&c| word(c) || c == b' ' || c == b'*') {
            return None;
        }
        at = close;
        while at < b && t[at].is_ascii_whitespace() {
            at += 1;
        }
    }
    let name_start = at;
    while at < b && word(t[at]) {
        at += 1;
    }
    if at == name_start || t[name_start].is_ascii_digit() {
        return None;
    }
    let name = std::str::from_utf8(&t[name_start..at]).ok()?;
    if NOT_CALLS.contains(&name) {
        return None;
    }
    while at < b && t[at].is_ascii_whitespace() {
        at += 1;
    }
    if at >= b || t[at] != b'(' {
        return None;
    }
    (closing(t, at, b)? == b).then_some(at)
}

/// Whether `before` declares `callee` as returning `void` (`void callee(` with only spaces between).
fn declared_void(before: &str, callee: &str) -> bool {
    let b = before.as_bytes();
    let mut from = 0;
    while let Some(at) = before[from..].find(callee).map(|p| p + from) {
        from = at + callee.len();
        if at > 0 && word(b[at - 1]) || from < b.len() && word(b[from]) {
            continue;
        }
        let after = before[from..].trim_start();
        let lead = before[..at].trim_end();
        if after.starts_with('(') && lead.ends_with("void") && !lead[..lead.len() - 4].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
            return true;
        }
    }
    false
}

/// The top-level argument spans of the call whose `(` is at `open` and `)` just before `close`.
fn arguments(t: &[u8], open: usize, close: usize) -> Vec<(usize, usize)> {
    let (mut spans, mut depth, mut start) = (vec![], 0i32, open + 1);
    for at in open + 1..close - 1 {
        match t[at] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b',' if depth == 0 => {
                spans.push((start, at));
                start = at + 1;
            }
            _ => {}
        }
    }
    spans.push((start, close - 1));
    spans
}

/// `unguarded`, without the children that pass a call an argument the target never sets (`call_slots::gains_fit`).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out = unguarded(source, name);
    out.retain(|(_, child)| super::call_slots::gains_fit(source, child, name, asm));
    out
}

fn unguarded(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let text: String = part.source.iter().collect();
    let clean: String = part.clean.iter().collect();
    if !text.is_ascii() || clean.len() != text.len() {
        return vec![];
    }
    let (t, s) = (clean.as_bytes(), text.as_bytes());
    let (opening, end) = (part.opening, part.end.min(t.len()));
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut semi = opening + 1;
    while semi < end && out.len() < LIMIT {
        if t[semi] != b';' {
            semi += 1;
            continue;
        }
        let here = semi;
        semi += 1;
        // The statement ending at `here`, from just after the previous `;`, `{` or `}`.
        let start = (opening..here).rev().find(|&i| matches!(t[i], b';' | b'{' | b'}')).map_or(opening + 1, |i| i + 1);
        let (a, b) = trimmed(t, start, here);
        if a == b || t[a] == b'(' {
            continue;
        }
        let Some(paren) = whole_call(t, a, b) else { continue };
        // A call to a function declared `void` has no value to pass.
        let callee = clean[a..paren].trim_end();
        if declared_void(&clean[..opening], callee) {
            continue;
        }
        // The next statement, in the same block: a call (or an assignment of one) with call arguments.
        let Some(next_semi) = (here + 1..end).find(|&i| t[i] == b';') else { continue };
        if t[here + 1..next_semi].iter().any(|&c| c == b'{' || c == b'}') {
            continue;
        }
        let (na, nb) = trimmed(t, here + 1, next_semi);
        let mut call_at = na;
        if let Some(eq) = (na..nb).find(|&i| t[i] == b'=') {
            let lhs = &t[na..eq];
            if eq + 1 < nb && t[eq + 1] != b'=' && lhs.iter().all(|&c| word(c) || c.is_ascii_whitespace()) {
                call_at = trimmed(t, eq + 1, nb).0;
            }
        }
        let Some(open) = whole_call(t, call_at, nb) else { continue };
        let spans = arguments(t, open, nb);
        let folded = std::str::from_utf8(&s[a..b]).unwrap();
        for &(x, y) in &spans {
            let (xa, xb) = trimmed(t, x, y);
            if xa == xb || whole_call(t, xa, xb).is_none() {
                continue;
            }
            let argument = std::str::from_utf8(&s[xa..xb]).unwrap();
            for replacement in [folded.to_string(), format!("{folded}, {argument}")] {
                // Before the statement (its line dropped when it is alone on it), what lies between it and the
                // argument, the replacement, then the rest.
                let between = &text[here + 1..xa];
                let between = between.strip_prefix('\n').or_else(|| between.strip_prefix("\r\n")).unwrap_or(between);
                let mut child = String::with_capacity(s.len() + folded.len());
                let line_start = text[..a].rfind('\n').map_or(0, |p| p + 1);
                if text[line_start..a].trim().is_empty() {
                    child.push_str(&text[..line_start]);
                } else {
                    child.push_str(&text[..a]);
                }
                child.push_str(between);
                child.push_str(&replacement);
                child.push_str(&text[xb..]);
                if !out.iter().any(|(_, c)| c.iter().copied().eq(child.chars())) {
                    out.push((cs(FAMILY), cs(&child)));
                }
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "discarded_call_argument_fold.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or(""))), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEST: &str = "void f(s32 arg0) {\n    s32 sp3C;\n\n    sp3C = (s32)alloc(size((s32)D_5B9AB0, arg0));\n    size((s32)D_5B9AB0, arg0);\n    log((s32)D_228, (s32)D_264, size((s32)D_5B9AB0, arg0), now(), sp3C, now());\n    load((s32)D_5B9AB0, sp3C, arg0);\n}\n";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &[]).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn folds_the_discarded_call_in_place_of_the_first_guessed_argument() {
        let got = children(BEST);
        let want = "void f(s32 arg0) {\n    s32 sp3C;\n\n    sp3C = (s32)alloc(size((s32)D_5B9AB0, arg0));\n    log((s32)D_228, (s32)D_264, size((s32)D_5B9AB0, arg0), size((s32)D_5B9AB0, arg0), sp3C, now());\n    load((s32)D_5B9AB0, sp3C, arg0);\n}\n";
        assert!(got.iter().any(|c| c == want), "{got:#?}");
        // Inserted before an argument, keeping it.
        assert!(got.iter().any(|c| c.contains("log((s32)D_228, (s32)D_264, size((s32)D_5B9AB0, arg0), size((s32)D_5B9AB0, arg0), now(), sp3C, now());")));
        // The statement is gone from every child.
        assert!(got.iter().all(|c| !c.contains("\n    size((s32)D_5B9AB0, arg0);\n")));
        assert!(got.len() <= LIMIT);
    }

    #[test]
    fn leaves_calls_without_call_arguments_and_other_blocks_alone() {
        assert!(children("void f(s32 a) {\n    g(a);\n    h(a, 1);\n}\n").is_empty());
        assert!(children("void f(s32 a) {\n    g(a);\n    if (a) {\n        h(a, k());\n    }\n}\n").is_empty());
        assert!(children("void f(s32 a) {\n    a = g(a);\n    h(a, k());\n}\n").is_empty());
        assert!(children("void f(s32 a) {\n    return;\n}\n").is_empty());
        // A `void` callee cannot be an argument.
        assert!(children("void g(s32);\nvoid f(s32 a) {\n    g(a);\n    h(a, k());\n}\n").is_empty());
    }

    #[test]
    fn folds_into_an_assigned_call() {
        let got = children("void f(s32 a) {\n    s32 r;\n    g(a);\n    r = h(a, k());\n}\n");
        assert!(got.iter().any(|c| c.contains("    s32 r;\n    r = h(a, g(a));\n")), "{got:#?}");
    }
}
