//! Rust-only repair: a call nested in another call's argument list, `F(G(x));`, written through a local the function
//! already fills from `G` elsewhere: `L = G(x); F(L);`.
//!
//! GCC 2.7.2's global allocator ranks pseudos by `floor_log2(refs) * refs / live` (`global.c`), with every reference
//! weighted by its loop depth (`flow.c`). A scratch local that holds one call's result in several blocks of a loop
//! (`h = getHandle(a); if (test(h)) .. setFlag(h);`) is one pseudo; naming one more nested result through it adds a
//! weighted set and use, which can lift it past a loop's induction pointer into the lower saved register, while the
//! nested form passes the value straight from `$v0` to `$a0` and leaves the rank alone. A 322-instruction debris task
//! of an N64 game (KMC GCC 2.7.2, `-O2 -g`): `clearLinkTagBit(getDebrisHandle(a->node->handle, 0));` written as
//! `h = getDebrisHandle(a->node->handle, 0); clearLinkTagBit(h);` moved `h` from `$s2` to `$s0` and the actor-loop
//! pointer and counter to `$s1`/`$s2`: 3375 -> 0 in one edit, with no instruction added.
//!
//! The rewrite is offered only when it cannot change what the program computes: `L` is never address-taken, it is
//! already assigned from the same callee (so its type holds `G`'s result), the outer call is a statement of its own
//! whose other arguments are plain names or numbers (the evaluation order stays the same), and every read of `L` is
//! preceded, in straight-line code inside the same loop body, by an assignment that the new statement does not fall
//! between. Children: each site alone, then all sites together.
use super::csource::{blank, find};
use super::pattern_repairs::close;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "nested_call_local_name",
    families: &["nested_call_local_name"],
    needs: &["source", "name"],
    order: 431,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "nested_call_local_name";
const LIMIT: usize = 8;

type Text = Vec<char>;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn ident_at(t: &[char], i: usize) -> Option<(usize, String)> {
    if i >= t.len() || !(t[i].is_ascii_alphabetic() || t[i] == '_') || (i > 0 && is_ident(t[i - 1])) {
        return None;
    }
    let j = (i..t.len()).find(|&j| !is_ident(t[j])).unwrap_or(t.len());
    Some((j, t[i..j].iter().collect()))
}

fn skip_ws(t: &[char], mut i: usize, end: usize) -> usize {
    while i < end && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// Index of the last non-space character before `i`, or `usize::MAX`.
fn back_ws(t: &[char], mut i: usize) -> usize {
    while i > 0 {
        i -= 1;
        if !t[i].is_whitespace() {
            return i;
        }
    }
    usize::MAX
}

/// The text at `i` begins a statement: the previous non-space character ends one.
fn starts_statement(t: &[char], i: usize, open: usize) -> bool {
    let p = back_ws(t, i);
    p == usize::MAX || p < open || matches!(t[p], ';' | '{' | '}' | ':')
}

/// Unclosed `(` between `open` and `i`: a statement inside a `for (..)` header is not one of its own.
fn paren_depth(t: &[char], open: usize, i: usize) -> i64 {
    t[open..i].iter().map(|&c| (c == '(') as i64 - (c == ')') as i64).sum()
}

const KEYWORDS: [&str; 12] = ["if", "for", "while", "do", "switch", "return", "sizeof", "else", "case", "goto", "break", "continue"];

/// Occurrences of identifier `name` in `t[open..end]`: (start, is_assignment_target).
fn occurrences(t: &[char], open: usize, end: usize, name: &str) -> Vec<(usize, bool)> {
    let mut out = vec![];
    let mut i = open;
    while i < end {
        if let Some((j, w)) = ident_at(t, i) {
            if w == name {
                let k = skip_ws(t, j, end);
                let assign = k < end && t[k] == '=' && (k + 1 >= end || t[k + 1] != '=') && starts_statement(t, i, open);
                out.push((i, assign));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// Whether the block opened by `{` at `b` is a loop body (`for (..)`, `while (..)` or `do`).
fn loop_block(t: &[char], b: usize) -> bool {
    let p = back_ws(t, b);
    if p == usize::MAX {
        return false;
    }
    if t[p] == 'o' && p >= 1 && t[p - 1] == 'd' && (p < 2 || !is_ident(t[p - 2])) {
        return true;
    }
    if t[p] != ')' {
        return false;
    }
    let mut depth = 0i64;
    let mut q = p as isize;
    while q >= 0 {
        match t[q as usize] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        q -= 1;
    }
    if q <= 0 {
        return false;
    }
    let k = back_ws(t, q as usize);
    if k == usize::MAX {
        return false;
    }
    let mut s = k;
    while s > 0 && is_ident(t[s - 1]) {
        s -= 1;
    }
    let word: String = t[s..=k].iter().collect();
    word == "for" || word == "while"
}

/// The start of the statement containing position `r` (just after the previous `;`, `{` or `}` outside parentheses).
fn statement_start(t: &[char], r: usize, open: usize) -> usize {
    let mut i = r;
    let mut depth = 0i64;
    while i > open {
        let c = t[i - 1];
        if c == ')' {
            depth += 1;
        } else if c == '(' {
            depth -= 1;
        } else if depth <= 0 && matches!(c, ';' | '{' | '}') {
            return i;
        }
        i -= 1;
    }
    open + 1
}

/// The occurrence at `r` is the name a declaration introduces (`s32 h;`, `T *h, *k;`): the statement before it is
/// type words and stars only, and its first word is not a keyword (`return h;`).
fn declaration(t: &[char], r: usize, open: usize) -> bool {
    let st = statement_start(t, r, open);
    let before: String = t[st..r].iter().collect();
    let words: Vec<&str> = before.split(|c: char| c.is_whitespace() || c == '*' || c == ',').filter(|w| !w.is_empty()).collect();
    !words.is_empty()
        && !KEYWORDS.contains(&words[0])
        && before.chars().all(|c| is_ident(c) || c.is_whitespace() || c == '*' || c == ',')
}

/// The assignment that every path to the read at `r` passes, found backwards in straight-line code: inner blocks
/// behind it are skipped whole, enclosing blocks are left through their `{` (a loop body only when the new statement
/// at `site` is outside it). A label or a
/// `?:` ends the search (a jump may arrive there).
fn dominating_assignment(t: &[char], r: usize, open: usize, assigns: &[usize], site: usize) -> Option<usize> {
    let mut i = statement_start(t, r, open);
    while i > open + 1 {
        i -= 1;
        let c = t[i];
        if c == '}' {
            let mut depth = 0i64;
            let mut q = i as isize;
            while q > open as isize {
                match t[q as usize] {
                    '}' => depth += 1,
                    '{' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                q -= 1;
            }
            i = q as usize;
            continue;
        }
        if c == '{' {
            // leaving a loop body is fine unless the new statement is inside it (it would reach the read again
            // through the back edge)
            if loop_block(t, i) {
                let inside = match close(t, i, '{', '}') {
                    Some(e) => site > i && site < e,
                    None => true,
                };
                if inside {
                    return None;
                }
            }
            continue;
        }
        if c == ':' {
            return None;
        }
        if assigns.contains(&i) {
            return Some(i);
        }
    }
    None
}

struct Site {
    /// The outer call statement, from its first character to its `;` (exclusive).
    start: usize,
    end: usize,
    /// The nested call `G(..)`.
    call: (usize, usize),
    local: String,
}

fn sites(t: &[char], open: usize, end: usize) -> Vec<Site> {
    // locals filled from a callee: `L = G(` at a statement's start
    let mut filled: Vec<(String, String)> = vec![];
    let mut i = open + 1;
    while i < end {
        if let Some((j, w)) = ident_at(t, i) {
            if !KEYWORDS.contains(&w.as_str()) && starts_statement(t, i, open) {
                let k = skip_ws(t, j, end);
                if k < end && t[k] == '=' && t.get(k + 1) != Some(&'=') {
                    let g0 = skip_ws(t, k + 1, end);
                    if let Some((g1, g)) = ident_at(t, g0) {
                        let p = skip_ws(t, g1, end);
                        if p < end && t[p] == '(' && !KEYWORDS.contains(&g.as_str()) && !filled.contains(&(w.clone(), g.clone())) {
                            filled.push((w.clone(), g));
                        }
                    }
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    let mut out = vec![];
    let mut i = open + 1;
    while i < end && out.len() < LIMIT {
        let Some((j, f)) = ident_at(t, i) else {
            i += 1;
            continue;
        };
        if KEYWORDS.contains(&f.as_str()) || !starts_statement(t, i, open) || paren_depth(t, open, i) != 0 {
            i = j;
            continue;
        }
        let p = skip_ws(t, j, end);
        if p >= end || t[p] != '(' {
            i = j;
            continue;
        }
        // `close` answers the index just past the closing bracket.
        let Some(q) = close(t, p, '(', ')') else { break };
        let semi = skip_ws(t, q, end);
        if semi >= end || t[semi] != ';' {
            i = j;
            continue;
        }
        let mut args: Vec<(usize, usize)> = vec![];
        let mut depth = 0i64;
        let mut a0 = p + 1;
        for k in p + 1..q - 1 {
            match t[k] {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => {
                    args.push((a0, k));
                    a0 = k + 1;
                }
                _ => {}
            }
        }
        args.push((a0, q - 1));
        for (n, &(a, b)) in args.iter().enumerate() {
            let s = skip_ws(t, a, b);
            let Some((g1, g)) = ident_at(t, s) else { continue };
            let gp = skip_ws(t, g1, b);
            if gp >= b || t[gp] != '(' {
                continue;
            }
            let Some(gq) = close(t, gp, '(', ')') else { continue };
            if skip_ws(t, gq, b) != b {
                continue;
            }
            let others_plain = args.iter().enumerate().all(|(m, &(x, y))| {
                m == n || {
                    let w: String = t[x..y].iter().collect::<String>().trim().to_string();
                    !w.is_empty() && w.chars().all(|c| is_ident(c) || c == '.' || c == '-')
                }
            });
            if !others_plain {
                continue;
            }
            for (local, _) in filled.iter().filter(|(_, callee)| *callee == g) {
                out.push(Site { start: i, end: semi, call: (s, gq), local: local.clone() });
            }
        }
        i = semi + 1;
    }
    out
}

fn safe(t: &[char], open: usize, end: usize, site: &Site) -> bool {
    let occ = occurrences(t, open, end, &site.local);
    for &(o, _) in &occ {
        let p = back_ws(t, o);
        if p != usize::MAX && t[p] == '&' && (p == 0 || t[p - 1] != '&') {
            return false;
        }
    }
    let assigns: Vec<usize> = occ.iter().filter(|o| o.1).map(|o| o.0).collect();
    for &(r, assign) in &occ {
        if assign || declaration(t, r, open) {
            continue;
        }
        let Some(a) = dominating_assignment(t, r, open, &assigns, site.start) else { return false };
        if site.start > a && site.start < r {
            return false;
        }
    }
    true
}

fn apply(source: &[char], site: &Site, edits: &mut Vec<(usize, usize, String)>) {
    let indent: String = {
        let mut s = site.start;
        while s > 0 && source[s - 1] != '\n' {
            s -= 1;
        }
        source[s..site.start].iter().take_while(|c| c.is_whitespace()).collect()
    };
    let call: String = source[site.call.0..site.call.1].iter().collect();
    let head: String = source[site.start..site.call.0].iter().collect();
    let tail: String = source[site.call.1..site.end].iter().collect();
    let text = format!("{} = {call};\n{indent}{head}{}{tail}", site.local, site.local);
    edits.push((site.start, site.end, text));
}

fn rewrite(source: &[char], edits: &[(usize, usize, String)]) -> Text {
    let mut out = source.to_vec();
    let mut sorted: Vec<&(usize, usize, String)> = edits.iter().collect();
    sorted.sort_by_key(|e| std::cmp::Reverse(e.0));
    for (a, b, t) in sorted {
        out.splice(*a..*b, t.chars());
    }
    out
}

/// `variants(source, name)`: (family, child) pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(open) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, open, '{', '}') else { return vec![] };
    let found: Vec<Site> = sites(&clean, open, end).into_iter().filter(|s| safe(&clean, open, end, s)).collect();
    let mut kids: Vec<Text> = vec![];
    for s in &found {
        let mut e = vec![];
        apply(source, s, &mut e);
        kids.push(rewrite(source, &e));
    }
    if found.len() > 1 {
        let mut e: Vec<(usize, usize, String)> = vec![];
        for s in &found {
            if e.iter().all(|x| x.0 != s.start) {
                apply(source, s, &mut e);
            }
        }
        kids.push(rewrite(source, &e));
    }
    let mut seen: Vec<Text> = vec![];
    let mut res = vec![];
    for t in kids {
        if t != source && !seen.contains(&t) {
            seen.push(t.clone());
            res.push((cs(FAMILY), t));
        }
    }
    res
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_call_local_name.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const LOOP: &str = "void f(S *s) {\n    s32 i;\n    s32 h;\n    for (i = 0; i < 5; i++) {\n        if (s->b[i] != NULL) {\n            h = getHandle(s->b[i], 0);\n            if (isSet(h)) {\n                drop(s->b[i]);\n            } else if (!step(s->b[i])) {\n                setFlag(h);\n                clearTag(getHandle(s->a[i], 0));\n            } else {\n                continue;\n            }\n        }\n        if (s->a[i] != NULL) {\n            h = getHandle(s->a[i], 0);\n            if (isSet(h)) {\n                drop(s->a[i]);\n            }\n            setFlag(h);\n        }\n    }\n}\n";

    #[test]
    fn names_the_nested_result_through_the_scratch_local() {
        let out = kids(LOOP);
        assert!(
            out.iter().any(|t| t.contains("setFlag(h);\n                h = getHandle(s->a[i], 0);\n                clearTag(h);\n")),
            "{out:?}"
        );
    }

    #[test]
    fn allows_a_read_in_an_inner_loop_the_new_statement_is_outside_of() {
        let src = "void f(S *s) {\n    s32 i;\n    s32 j;\n    s32 h;\n    for (i = 0; i < 5; i++) {\n        h = getHandle(s->b[i], 0);\n        setFlag(h);\n        clearTag(getHandle(s->a[i], 0));\n        h = getHandle(s->a[i], 0);\n        for (j = 0; j < 4; j++) {\n            if (hit(j)) {\n                setFlag(h);\n                break;\n            }\n        }\n    }\n}\n";
        assert!(kids(src).iter().any(|t| t.contains("setFlag(h);\n        h = getHandle(s->a[i], 0);\n        clearTag(h);")), "{:?}", kids(src));
    }

    #[test]
    fn refuses_when_the_local_is_read_after_the_call() {
        let src = "void f(S *s) {\n    s32 h;\n    h = getHandle(s, 0);\n    clearTag(getHandle(s->a, 0));\n    setFlag(h);\n}\n";
        assert!(kids(src).is_empty(), "{:?}", kids(src));
    }

    #[test]
    fn refuses_when_the_next_iteration_reads_the_old_value() {
        let src = "void f(S *s) {\n    s32 i;\n    s32 h;\n    h = getHandle(s, 0);\n    for (i = 0; i < 5; i++) {\n        setFlag(h);\n        clearTag(getHandle(s->a[i], 0));\n    }\n}\n";
        assert!(kids(src).is_empty(), "{:?}", kids(src));
    }

    #[test]
    fn refuses_an_address_taken_local_and_another_callee() {
        let src = "void f(S *s) {\n    s32 h;\n    h = getHandle(s, 0);\n    g(&h);\n    clearTag(getHandle(s->a, 0));\n}\n";
        assert!(kids(src).is_empty(), "{:?}", kids(src));
        let src = "void f(S *s) {\n    s32 h;\n    h = getHandle(s, 0);\n    setFlag(h);\n    clearTag(other(s->a, 0));\n}\n";
        assert!(kids(src).is_empty(), "{:?}", kids(src));
    }

    #[test]
    fn keeps_argument_order_when_other_arguments_are_expressions() {
        let src = "void f(S *s) {\n    s32 h;\n    h = getHandle(s, 0);\n    setFlag(h);\n    put(s->x + 1, getHandle(s->a, 0));\n}\n";
        assert!(kids(src).is_empty(), "{:?}", kids(src));
        let src = "void f(S *s) {\n    s32 h;\n    h = getHandle(s, 0);\n    setFlag(h);\n    put(3, getHandle(s->a, 0));\n}\n";
        assert!(kids(src).iter().any(|t| t.contains("h = getHandle(s->a, 0);\n    put(3, h);")), "{:?}", kids(src));
    }
}
