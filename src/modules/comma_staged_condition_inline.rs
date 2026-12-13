//! Rust-only repair: conditions staged through locals in comma groups, written as the plain tests they stage.
//!
//! ```text
//! s32 mode = *(s16 *)p;                         if ((*(s16 *)p == 0x18) || ((*(u16 *)(p + 0x16) & 0x80)) ||
//! s32 test = 0x18;                                  ((*(s16 *)(p + 0xE)) == 13)) {
//! if ((mode == test) ||                    ->       if ((*(s16 *)p == 0x18) || ..) {
//!     (test = *(u16 *)(p + 0x16) & 0x80,
//!      test != 0 && (test = 0x18, 1)) ||
//!     (mode = *(s16 *)(p + 0xE), test = 13,
//!      mode == test && (test = 0x18, mode = *(s16 *)p, 1))) {
//!     if ((mode == test) || ..) {
//! ```
//!
//! and `(a = (x != 0), b = (y == 24), b |= a, b != 0)` as `((y == 24) | (x != 0))`.
//!
//! A search (and m2c) stages a test through locals: each comma group assigns them and ends in the test, and a group
//! that changed a local the code reads later restores it (`&& (v = old, 1)`). Folded, the test reads memory where the
//! game's code did. GCC 2.7.2's cse keeps a `HImode` value it loaded for a sign-extended compare, so the staged local
//! hid the reload the target does before the inner test; the plain repeated test gives it back. On a 686-instruction
//! N64 collision loop (SN GCC 2.7.2, `-O2`) the bitwise-or form took 895 to 560 and the repeated mode test 560 to 410;
//! this repair takes 895 (both stagings) and 560 (the mode test) straight to 410, and 960 to 480 after `comma_copy_fold`.
//!
//! The locals are evaluated, not guessed: each group starts from the values the locals were declared with, applies its
//! assignments in order (`=`, `|=`, `&=`, `+=`, `^=`), drops a restoring `&& (.., 1)` and substitutes what is left;
//! `v != 0` of a staged `v` is the staged value itself and `v == 0` its negation. A read outside the groups takes the
//! declared value. Offered when every assignment to those locals is inside such a group, their initialisers are free of
//! calls and side effects, and nothing takes their address; the declarations are dropped.

use super::integer_repair_support::{edit, view_with_defines, IDENT};
use super::pattern_repairs::{close, re, whole_group, Edit};
use super::{cs, RustRepairMeta};
use std::collections::HashMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "comma_staged_condition_inline",
    families: &["comma_staged_condition_inline"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

const FAMILY: &str = "comma_staged_condition_inline";

type Text = Vec<char>;
type Env = HashMap<String, Option<String>>;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The top-level comma-separated items of `t`.
fn items(t: &[char]) -> Vec<String> {
    let (mut out, mut depth, mut start) = (vec![], 0i32, 0);
    for (k, &c) in t.iter().enumerate() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(t[start..k].iter().collect());
                start = k + 1;
            }
            _ => {}
        }
    }
    out.push(t[start..].iter().collect());
    out
}

fn simple(t: &str) -> bool {
    let t = t.trim();
    !t.is_empty() && (t.chars().all(is_ident) || whole_group(&t.chars().collect::<Vec<_>>()))
}

fn wrap(t: &str) -> String {
    let t = t.trim();
    if simple(t) { t.to_string() } else { format!("({t})") }
}

/// `v op= e` (or `v = e`) of a staged local: the local, the operator (`""` for `=`) and the expression.
fn assignment(item: &str, staged: &Env) -> Option<(String, String, String)> {
    let item: Vec<char> = item.trim().chars().collect();
    let m = re(&format!(r"^({IDENT})\s*(\||&|\+|\^)?=(?!=)\s*")).match_at(&item, 0)?;
    let name: String = item[m[2]?..m[3]?].iter().collect();
    if !staged.contains_key(&name) {
        return None;
    }
    let op: String = m[4].map(|a| item[a..m[5].unwrap()].iter().collect()).unwrap_or_default();
    Some((name, op, item[m[1]?..].iter().collect()))
}

/// Whether the `(` at `at` opens a call's arguments (an identifier other than a keyword right before it).
fn call_paren(t: &[char], at: usize) -> bool {
    let mut k = at;
    while k > 0 && t[k - 1].is_whitespace() {
        k -= 1;
    }
    if k == 0 || !(is_ident(t[k - 1]) || t[k - 1] == ']') {
        return false;
    }
    let end = k;
    while k > 0 && is_ident(t[k - 1]) {
        k -= 1;
    }
    let word: String = t[k..end].iter().collect();
    !["if", "while", "return", "switch", "sizeof"].contains(&word.as_str())
}

/// `t` with each staged comma group evaluated and each other read of a staged local replaced by its value in `env`.
fn rewrite(t: &[char], env: &Env) -> Option<String> {
    let mut out = String::new();
    let mut k = 0;
    while k < t.len() {
        let c = t[k];
        if c == '(' {
            let past = close(t, k, '(', ')')?;
            let inner = &t[k + 1..past - 1];
            let parts = items(inner);
            if !call_paren(t, k) && parts.len() > 1 && assignment(&parts[0], env).is_some() {
                out.push_str(&group(&parts, env)?);
            } else {
                out.push('(');
                out.push_str(&rewrite(inner, env)?);
                out.push(')');
            }
            k = past;
            continue;
        }
        if is_ident(c) && (k == 0 || !is_ident(t[k - 1])) {
            let mut e = k;
            while e < t.len() && is_ident(t[e]) {
                e += 1;
            }
            let word: String = t[k..e].iter().collect();
            let before: String = t[..k].iter().rev().skip_while(|c| c.is_whitespace()).take(2).collect();
            let member = before.starts_with('.') || before.starts_with('>');
            match env.get(&word) {
                Some(value) if !member => out.push_str(&wrap(value.as_ref()?)),
                _ => out.push_str(&word),
            }
            k = e;
            continue;
        }
        out.push(c);
        k += 1;
    }
    Some(out)
}

/// `test` without a trailing `&& (v = .., 1)` that only restores staged locals.
fn without_restore(test: &str, env: &Env) -> String {
    let t: Vec<char> = test.chars().collect();
    let mut depth = 0i32;
    let mut last_and = None;
    for k in 0..t.len() {
        match t[k] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '&' if depth == 0 && t.get(k + 1) == Some(&'&') => last_and = Some(k),
            _ => {}
        }
    }
    let Some(k) = last_and else { return test.to_string() };
    let tail: String = t[k + 2..].iter().collect();
    let tail = tail.trim();
    let tc: Vec<char> = tail.chars().collect();
    if tc.first() != Some(&'(') || close(&tc, 0, '(', ')') != Some(tc.len()) {
        return test.to_string();
    }
    let parts = items(&tc[1..tc.len() - 1]);
    let restores = parts.len() > 1
        && parts.last().is_some_and(|p| p.trim() == "1")
        && parts[..parts.len() - 1].iter().all(|p| assignment(p, env).is_some_and(|(_, op, _)| op.is_empty()));
    if restores { t[..k].iter().collect::<String>().trim_end().to_string() } else { test.to_string() }
}

/// One staged group (its items), evaluated in a copy of `outer`.
fn group(parts: &[String], outer: &Env) -> Option<String> {
    let mut env = outer.clone();
    let (last, assigns) = parts.split_last()?;
    for item in assigns {
        let (name, op, expr) = assignment(item, &env)?;
        let value = rewrite(&expr.chars().collect::<Vec<_>>(), &env)?;
        let next = if op.is_empty() {
            value.trim().to_string()
        } else {
            format!("{} {op} {}", wrap(env.get(&name)?.as_ref()?), wrap(&value))
        };
        env.insert(name, Some(next));
    }
    let last = last.trim();
    // A restoring group (`v = old, 1`) is only there for later readers, which take the declared value instead.
    if last == "1" {
        return Some("1".to_string());
    }
    let test: Vec<char> = without_restore(last, &env).chars().collect();
    if let Some(m) = re(&format!(r"^({IDENT})\s*(!=|==)\s*0[uU]?$")).match_at(&test, 0) {
        let name: String = test[m[2]?..m[3]?].iter().collect();
        if let Some(Some(value)) = env.get(&name) {
            let negate = test[m[4]?..m[5]?].iter().collect::<String>() == "==";
            return Some(if negate { format!("(!{})", wrap(value)) } else { wrap(value) });
        }
    }
    let value = rewrite(&test, &env)?;
    Some(wrap(&value))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, _defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(closing) = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    let (lo, hi) = (part.opening + 1, closing);
    let body = &clean[lo..hi];
    // Each declared local: its declaration's span (the whole line when it is alone on it) and its initialiser.
    let decl = re(&format!(
        r"(?m)^([ \t]*)(?:(?:const|volatile|unsigned|signed|register)\s+)*{IDENT}\s+({IDENT})\s*(?:=\s*([^;,{{}}]+?))?\s*;[ \t]*\n"
    ));
    let mut declared: HashMap<String, ((usize, usize), Option<String>)> = HashMap::new();
    for m in decl.find_all(body) {
        let name: String = body[m[4].unwrap()..m[5].unwrap()].iter().collect();
        let first: String = body[m[3].unwrap()..].iter().skip_while(|c| c.is_whitespace()).take_while(|&&c| is_ident(c)).collect();
        if ["return", "goto", "case", "else", "do"].contains(&first.as_str()) {
            continue;
        }
        let init: Option<String> = m[6].map(|a| body[a..m[7].unwrap()].iter().collect());
        if declared.contains_key(&name) {
            declared.insert(name, ((0, 0), Some("\u{0}".to_string())));
            continue;
        }
        declared.insert(name, ((lo + m[0].unwrap(), lo + m[1].unwrap()), init));
    }
    // The staged locals: declared once, assigned at the head of a comma group.
    let mut staged: Env = HashMap::new();
    let candidates: Env = declared.keys().map(|k| (k.clone(), None)).collect();
    let mut k = 0;
    while k < body.len() {
        if body[k] == '(' && !call_paren(body, k) {
            if let Some(past) = close(body, k, '(', ')') {
                let parts = items(&body[k + 1..past - 1]);
                if parts.len() > 1 {
                    for item in &parts[..parts.len() - 1] {
                        if let Some((name, _, _)) = assignment(item, &candidates) {
                            staged.insert(name, None);
                        }
                    }
                }
            }
        }
        k += 1;
    }
    if staged.is_empty() {
        return vec![];
    }
    let side_effects = re(&format!(r"\b{IDENT}\s*\(|\+\+|--|[^=!<>]=[^=]"));
    let mut env: Env = HashMap::new();
    let mut spans: Vec<(usize, usize)> = vec![];
    for name in staged.keys() {
        let ((a, b), init) = declared[name].clone();
        if init.as_deref() == Some("\u{0}") {
            return vec![];
        }
        if let Some(init) = &init {
            let text: Vec<char> = init.chars().collect();
            let calls = side_effects.find_all(&text).into_iter().any(|m| {
                let hit: String = text[m[0].unwrap()..m[1].unwrap()].iter().collect();
                !hit.trim_start().starts_with("sizeof")
            });
            if calls {
                return vec![];
            }
        }
        env.insert(name.clone(), init.clone());
        spans.push((a, b));
    }
    // Every write of a staged local must be inside a staged group: blank those groups and look for writes left over.
    let mut outside: Text = body.to_vec();
    for &(a, b) in &spans {
        for c in &mut outside[a - lo..b - lo] {
            *c = ' ';
        }
    }
    let mut k = 0;
    while k < outside.len() {
        if outside[k] == '(' && !call_paren(&outside, k) {
            if let Some(past) = close(&outside, k, '(', ')') {
                let parts = items(&outside[k + 1..past - 1]);
                if parts.len() > 1 && assignment(&parts[0], &staged).is_some() {
                    for c in &mut outside[k..past] {
                        *c = ' ';
                    }
                    k = past;
                    continue;
                }
            }
        }
        k += 1;
    }
    for name in staged.keys() {
        let write = re(&format!(r"(?<![\w.>])(?:{name}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|{name}\s*(?:\+\+|--)|(?:\+\+|--|(?&))\s*{name}\b)"));
        if write.search(&outside, 0).is_some() {
            return vec![];
        }
    }
    // Drop the declarations, then evaluate what is left.
    let mut cut: Vec<(usize, usize)> = spans.iter().map(|&(a, b)| (a - lo, b - lo)).collect();
    cut.sort();
    let mut kept: Text = vec![];
    let mut at = 0;
    for (a, b) in cut {
        kept.extend_from_slice(&body[at..a]);
        at = b;
    }
    kept.extend_from_slice(&body[at..]);
    let Some(text) = rewrite(&kept, &env) else { return vec![] };
    if text.contains('\u{0}') {
        return vec![];
    }
    // `clean` blanks comments and strings: only offer when the body had none, so the rewrite keeps the source's text.
    if source[lo..hi] != clean[lo..hi] {
        return vec![];
    }
    let edits: Vec<Edit> = vec![(lo, hi, cs(&text))];
    let child = edit(source, &edits);
    if child.as_slice() == source {
        return vec![];
    }
    vec![(cs(FAMILY), child)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "comma_staged_condition_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    #[test]
    fn folds_a_bitwise_or_staging() {
        let src = "void f(s32 x, s32 *a) {\n    s32 e;\n    s32 p;\n\n    if ((x > 0) || (p = (x != 0),\n         e = (D_801E1A12 == 0x18),\n         e |= p, e != 0)) {\n        if ((e = a[1] & 0xC00000u, e == 0u)) {\n            g();\n        }\n    }\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 1, "{k:#?}");
        assert!(k[0].contains("if ((x > 0) || ((D_801E1A12 == 0x18) | (x != 0))) {"), "{}", k[0]);
        assert!(k[0].contains("if ((!(a[1] & 0xC00000u))) {"), "{}", k[0]);
        assert!(!k[0].contains("s32 e;") && !k[0].contains("s32 p;"), "{}", k[0]);
    }

    #[test]
    fn folds_a_restored_mode_test() {
        let src = "void f(s8 *p) {\n    if (p != 0) {\n        s32 mode = *(s16 *)p;\n        s32 test = 0x18;\n\n        if ((mode == test) ||\n            (test = *(u16 *)(p + 0x16) & 0x80,\n             test != 0 && (test = 0x18, 1)) ||\n            (mode = *(s16 *)(p + 0xE),\n             test = 13,\n             mode == test &&\n             (test = 0x18, mode = *(s16 *)(p + 0), 1))) {\n            g(0);\n            if ((mode == test) || ((*(u16 *)(p + 0x16)) & 0x80)) {\n                g(1);\n            }\n        }\n    }\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 1, "{k:#?}");
        let want = "        if (((*(s16 *)p) == 0x18) ||\n            (*(u16 *)(p + 0x16) & 0x80) ||\n            ((*(s16 *)(p + 0xE)) == 13)) {\n";
        assert!(k[0].contains(want), "{}", k[0]);
        assert!(k[0].contains("if (((*(s16 *)p) == 0x18) || ((*(u16 *)(p + 0x16)) & 0x80)) {"), "{}", k[0]);
        assert!(!k[0].contains("s32 mode") && !k[0].contains("s32 test"), "{}", k[0]);
    }

    #[test]
    fn leaves_locals_written_outside_their_groups() {
        let src = "void f(s32 x) {\n    s32 e;\n\n    e = g();\n    if ((e = (x != 0), e != 0)) {\n        h(e);\n    }\n}\n";
        assert!(kids(src).is_empty(), "{:#?}", kids(src));
        let call = "void f(s32 x) {\n    s32 e = g();\n\n    if ((e = (x != 0), e != 0) || e) {\n        h(0);\n    }\n}\n";
        assert!(kids(call).is_empty(), "{:#?}", kids(call));
    }
}
