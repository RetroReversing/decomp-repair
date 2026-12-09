//! An `if` whose `else` holds another `if` that repeats the outer arm, written as one test joined with `||`:
//! `if (C) A else { T d = E; if (D) B else A }` as `if (C || !(D)) A else B` (`d` read once in `D`, inlined), and
//! `if (C) A else { if (D) A else B }` as `if (C || D) A else B`; the mirror (the nested `if` in the then-arm, the
//! repeated arm in the `else`) joins `!(C)` the same way.
//!
//! Why (an N64 SN GCC 2.8.1 `-O2 -mfp64` 702-instruction state function, matched by hand from 2090): one switch arm
//! picked a sound with `if (r % 100 < 50) a = 0xD; else { f64 d = ...; if (fabs(d) < 200.0) a = 8; else a = 0xD; }`.
//! jump.c cross-jumps the two `a = 0xD` arms into one block before reorg, so the float branch came out as
//! `bc1tl; li a0, 8` falling into the shared `li a0, 0xD`-less tail, one instruction short. Written as one test,
//! `if (r % 100 < 50 || !(fabs(d) < 200.0)) a = 0xD; else a = 8;`, the `||` makes two jumps to one `a = 0xD` arm, and
//! reorg fills both branches' slots from their targets without annulling (`bnez; li a0, 0xD` and `bc1t; li a0, 8`,
//! then `li a0, 0xD` on the fall-through), as the target has it: the last 4 differing rows -> 0.
//! `dup_arm_or_merge` handles braced arms with plain assignments staged before the nested `if`; this family takes
//! single-statement arms and the nested block's own initialised declarations, which is how m2c and hand edits write it.
//!
//! The negation is always `!(D)` (never a flipped comparison: for a float test that would change the NaN case and
//! the compare the compiler emits). A declaration is inlined only when it is read once, in `D`, and its initialiser
//! calls nothing and assigns nothing, so every child computes what the parent did.
use super::csource::{blank, find, strip};
use super::c_scan::normal;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "else_block_dup_arm_or",
    families: &["else_block_dup_arm_or"],
    needs: &["source", "name"],
    order: 1001,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "else_block_dup_arm_or";
const LIMIT: usize = 8;
type S = Vec<char>;

fn ident_char(c: char) -> bool { c.is_ascii_alphanumeric() || c == '_' }

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() { i += 1; }
    i
}

fn word_at(t: &[char], i: usize, w: &str) -> bool {
    let w: S = w.chars().collect();
    i + w.len() <= t.len() && t[i..i + w.len()] == w[..] && (i == 0 || !ident_char(t[i - 1]))
        && (i + w.len() == t.len() || !ident_char(t[i + w.len()]))
}

/// Index after the bracket matching the one at `i`.
fn close(t: &[char], i: usize, open: char, shut: char) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in t.iter().enumerate().skip(i) {
        if c == open { depth += 1; } else if c == shut {
            depth -= 1;
            if depth == 0 { return Some(k + 1); }
        }
    }
    None
}

fn word_hits(t: &[char], name: &str) -> Vec<usize> {
    let n: S = name.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i + n.len() <= t.len() {
        if word_at(t, i, name) { out.push(i); i += n.len(); } else { i += 1; }
    }
    out
}

/// One arm: a braced block, or one plain statement (no nested control flow) up to its `;`. Returns its end.
fn arm(clean: &[char], at: usize) -> Option<usize> {
    let at = skip_ws(clean, at);
    if clean.get(at) == Some(&'{') { return close(clean, at, '{', '}'); }
    for kw in ["if", "else", "for", "while", "do", "switch", "case", "default", "return", "goto", "break", "continue"] {
        if word_at(clean, at, kw) && !matches!(kw, "return") { return None; }
    }
    let mut depth = 0i32;
    for (k, &c) in clean.iter().enumerate().skip(at) {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' | '}' => return None,
            ';' if depth == 0 => return Some(k + 1),
            _ => {}
        }
    }
    None
}

/// `if (COND) ARM [else ARM]` at `at`: (condition span, then span, else span or None, end).
struct IfShape { cond: (usize, usize), then: (usize, usize), other: Option<(usize, usize)>, end: usize }

fn if_shape(clean: &[char], at: usize) -> Option<IfShape> {
    if !word_at(clean, at, "if") { return None; }
    let open = skip_ws(clean, at + 2);
    if clean.get(open) != Some(&'(') { return None; }
    let shut = close(clean, open, '(', ')')?;
    let then_at = skip_ws(clean, shut);
    let then_end = arm(clean, then_at)?;
    let after = skip_ws(clean, then_end);
    if !word_at(clean, after, "else") {
        return Some(IfShape { cond: (open + 1, shut - 1), then: (then_at, then_end), other: None, end: then_end });
    }
    let other_at = skip_ws(clean, after + 4);
    let other_end = if word_at(clean, other_at, "if") { if_shape(clean, other_at)?.end } else { arm(clean, other_at)? };
    Some(IfShape { cond: (open + 1, shut - 1), then: (then_at, then_end), other: Some((other_at, other_end)), end: other_end })
}

fn text(t: &[char], span: (usize, usize)) -> S { t[span.0..span.1].to_vec() }

/// Whether `e` calls something, assigns or steps a variable (so inlining it could change what runs).
fn has_effect(e: &[char]) -> bool {
    for (k, &c) in e.iter().enumerate() {
        if c == '(' {
            let mut j = k;
            while j > 0 && e[j - 1].is_whitespace() { j -= 1; }
            if j > 0 && ident_char(e[j - 1]) { return true; } // a call (a cast's `(` follows no identifier)
        }
        if c == '=' {
            let prev = if k > 0 { e[k - 1] } else { ' ' };
            let next = e.get(k + 1).copied().unwrap_or(' ');
            if next != '=' && !matches!(prev, '=' | '!' | '<' | '>') { return true; }
        }
        if (c == '+' || c == '-') && e.get(k + 1) == Some(&c) { return true; }
    }
    false
}

/// `T name = E;` declarations at the head of a block, then exactly one `if`/`else` and nothing else.
/// Returns (declarations (name, value), the inner if) or None.
fn block_with_if(source: &[char], clean: &[char], open: usize, shut: usize) -> Option<(Vec<(String, S)>, IfShape)> {
    let mut at = skip_ws(clean, open + 1);
    let mut decls = vec![];
    loop {
        if word_at(clean, at, "if") { break; }
        // A declaration with an initialiser: type words (and `*`), a name, `=`, a value, `;`.
        let semi = (at..shut).find(|&k| clean[k] == ';')?;
        let stmt = &clean[at..semi];
        let eq = stmt.iter().position(|&c| c == '=')?;
        if stmt.get(eq + 1) == Some(&'=') { return None; }
        let lhs = strip(&stmt[..eq]);
        let name_start = lhs.iter().rposition(|&c| !ident_char(c)).map_or(0, |i| i + 1);
        let name: String = lhs[name_start..].iter().collect();
        let ty = strip(&lhs[..name_start]);
        if name.is_empty() || ty.is_empty() || !ty.iter().all(|&c| ident_char(c) || c == '*' || c.is_whitespace()) {
            return None;
        }
        if ty.iter().collect::<String>().split_whitespace().any(|w| matches!(w, "static" | "return" | "goto")) {
            return None;
        }
        let value = strip(&source[at + eq + 1..semi]).to_vec();
        if has_effect(&value) { return None; }
        decls.push((name, value));
        at = skip_ws(clean, semi + 1);
    }
    let inner = if_shape(clean, at)?;
    inner.other?;
    if skip_ws(clean, inner.end) != shut - 1 { return None; }
    Some((decls, inner))
}

fn parenthesised(t: &[char]) -> bool { t.first() == Some(&'(') && close(t, 0, '(', ')') == Some(t.len()) }

fn simple(t: &[char]) -> bool { !t.is_empty() && t.iter().all(|&c| ident_char(c) || c == '.') }

/// `t`, wrapped in parentheses unless it already binds tighter than `||` (no top-level `?:`, `,` or assignment).
fn operand(t: &[char]) -> S {
    let t = strip(t);
    if simple(t) || parenthesised(t) { return t.to_vec(); }
    let mut depth = 0i32;
    let mut loose = false;
    for (k, &c) in t.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '?' | ',' if depth == 0 => loose = true,
            '=' if depth == 0 => {
                let prev = if k > 0 { t[k - 1] } else { ' ' };
                if t.get(k + 1) != Some(&'=') && !matches!(prev, '=' | '!' | '<' | '>') { loose = true; }
            }
            _ => {}
        }
    }
    if loose { [&['('][..], t, &[')'][..]].concat() } else { t.to_vec() }
}

fn not(t: &[char]) -> S {
    let t = strip(t);
    if t.first() == Some(&'!') && t.get(1) != Some(&'=') {
        let rest = strip(&t[1..]);
        if parenthesised(rest) { return strip(&rest[1..rest.len() - 1]).to_vec(); }
        if simple(rest) { return rest.to_vec(); }
    }
    let inner = if parenthesised(t) { strip(&t[1..t.len() - 1]) } else { t };
    if simple(inner) { [&['!'][..], inner].concat() } else { [&cs("!("), inner, &cs(")")].concat() }
}

/// `d`'s declarations inlined into the inner condition; None when one is read anywhere else or more than once.
fn inline(cond: &[char], decls: &[(String, S)], others: &[&[char]]) -> Option<S> {
    let mut cond = cond.to_vec();
    for (name, value) in decls.iter().rev() {
        let hits = word_hits(&cond, name);
        if hits.len() != 1 || others.iter().any(|o| !word_hits(o, name).is_empty()) { return None; }
        if decls.iter().any(|(_, v)| !word_hits(v, name).is_empty()) { return None; }
        let h = hits[0];
        let end = h + name.chars().count();
        let before = cond[..h].iter().rev().find(|c| !c.is_whitespace()).copied();
        let after = cond[end..].iter().find(|c| !c.is_whitespace()).copied();
        let enclosed = before == Some('(') && after == Some(')');
        let v = if enclosed || simple(value) || parenthesised(value) { value.clone() } else { [&['('][..], value, &[')'][..]].concat() };
        cond = [&cond[..h], &v[..], &cond[h + name.chars().count()..]].concat();
    }
    Some(cond)
}

fn same(a: &[char], b: &[char]) -> bool {
    let unbrace = |t: &[char]| {
        let t = strip(t);
        if t.first() == Some(&'{') && close(t, 0, '{', '}') == Some(t.len()) { strip(&t[1..t.len() - 1]).to_vec() } else { t.to_vec() }
    };
    normal(&unbrace(a)) == normal(&unbrace(b))
}

/// The rewritten statement for one site, or None.
fn rewrite(source: &[char], clean: &[char], at: usize) -> Option<(usize, usize, S)> {
    let outer = if_shape(clean, at)?;
    let other = outer.other?;
    let c = text(source, outer.cond);
    // The nested `if` is in the else arm (braced block or a bare `else if`), or in a braced then arm.
    for nested_in_else in [true, false] {
        let span = if nested_in_else { other } else { outer.then };
        let plain = if nested_in_else { outer.then } else { other };
        let found = if clean[span.0] == '{' {
            block_with_if(source, clean, span.0, span.1)
        } else if nested_in_else && word_at(clean, span.0, "if") {
            if_shape(clean, span.0).filter(|i| i.other.is_some() && i.end == span.1).map(|i| (vec![], i))
        } else {
            None
        };
        let Some((decls, inner)) = found else { continue };
        let Some(other_span) = inner.other else { continue };
        let x = text(source, inner.then);
        let y = text(source, other_span);
        let a = text(source, plain);
        let Some(d) = inline(&text(source, inner.cond), &decls, &[&x, &y]) else { continue };
        let reach = if nested_in_else { operand(&c) } else { not(&c) };
        let (test, rest) = if same(&a, &y) { (not(&d), x) } else if same(&a, &x) { (operand(&d), y) } else { continue };
        let head: S = [&cs("if ("), &reach[..], &cs(" || "), &test[..], &cs(") ")].concat();
        let ls = (0..at).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1);
        let indent: S = source[ls..at].iter().copied().take_while(|c| c.is_whitespace()).collect();
        let out = [&head[..], strip(&a), &cs("\n"), &indent, &cs("else "), strip(&rest)].concat();
        return Some((at, outer.end, out));
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = hi.min(clean.len());
    let Some(open) = (lo..hi).find(|&i| clean[i] == '{') else { return vec![] };
    let mut sites = vec![];
    let mut done = open;
    for at in word_hits(&clean[..hi], "if") {
        if at <= open || at < done { continue; }
        // Skip the `if` of an `else if` (its outer chain was offered from the first `if`).
        let mut j = at;
        while j > 0 && clean[j - 1].is_whitespace() { j -= 1; }
        if j >= 4 && word_at(&clean, j - 4, "else") { continue; }
        if let Some(site) = rewrite(source, &clean, at) {
            done = site.1;
            sites.push(site);
        }
    }
    let mut out: Vec<(S, S)> = vec![];
    let mut push = |t: S, out: &mut Vec<(S, S)>| {
        if t != source && !out.iter().any(|(_, o)| *o == t) && out.len() < LIMIT { out.push((cs(FAMILY), t)); }
    };
    if sites.is_empty() { return out; }
    let mut every = source.to_vec();
    for (s, e, t) in sites.iter().rev() { every = [&every[..*s], &t[..], &every[*e..]].concat(); }
    push(every, &mut out);
    if sites.len() > 1 {
        for (s, e, t) in &sites { push([&source[..*s], &t[..], &source[*e..]].concat(), &mut out); }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "else_block_dup_arm_or.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(s: &str) -> S { super::fmt::text(s) }

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SOUND: &str = "void f(void) {\n    s32 v = g();\n    s32 a;\n    if (v % 100 < 50) a = 0xD;\n    else {\n        f64 d = P->y - Q;\n        if (__builtin_fabs(d) < 200.0) a = 8;\n        else a = 0xD;\n    }\n    h(a, 0x64);\n}\n";

    #[test]
    fn joins_the_repeated_arm_with_the_negated_inner_test() {
        let out = texts(SOUND);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("    if (v % 100 < 50 || !(__builtin_fabs(P->y - Q) < 200.0)) a = 0xD;\n    else a = 8;\n    h(a, 0x64);"), "{}", out[0]);
        assert!(!out[0].contains("f64 d"), "{}", out[0]);
    }

    #[test]
    fn bare_else_if_and_then_arm_repeat() {
        let src = "void f(s32 c, s32 e) {\n    if (c) { x = 1; }\n    else if (e > 2) { x = 1; }\n    else { x = 2; }\n}\n";
        let out = texts(src);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("if (c || e > 2) { x = 1; }\n    else { x = 2; }"), "{}", out[0]);
    }

    #[test]
    fn nested_in_the_then_arm_joins_the_negated_outer_test() {
        let src = "void f(s32 c, s32 e) {\n    if (c) {\n        if (e) y = 3;\n        else y = 4;\n    } else y = 3;\n}\n";
        let out = texts(src);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("if (!c || e) y = 3;\n    else y = 4;"), "{}", out[0]);
    }

    #[test]
    fn leaves_declarations_read_twice_or_with_calls() {
        let twice = "void f(void) {\n    if (c) a = 1;\n    else {\n        s32 d = q;\n        if (d < 3) a = d;\n        else a = 1;\n    }\n}\n";
        assert!(texts(twice).is_empty());
        let call = "void f(void) {\n    if (c) a = 1;\n    else {\n        s32 d = q();\n        if (d < 3) a = 2;\n        else a = 1;\n    }\n}\n";
        assert!(texts(call).is_empty());
        let differ = "void f(void) {\n    if (c) a = 1;\n    else {\n        if (e) a = 2;\n        else a = 3;\n    }\n}\n";
        assert!(texts(differ).is_empty());
    }
}
