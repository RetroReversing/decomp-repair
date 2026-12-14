//! Rust-only repair: two exits that compute one expression of two different locals, merged into one statement
//! after a copy of one local into the other.
//!
//! m2c (and a search) writes a function's shared tail once per value that reaches it: `X = (u32) base << 16; goto
//! exit;` on one path and `done: X = (u32) result << 16; exit: return X >> 16;` on the other. The compiler keeps
//! both shifts, each in the register its own value has, while the game wrote one shift of one variable and copied
//! the other value into it at the join (`done: base = result; shift: X = (u32) base << 16;`): the target shows a
//! `move $a0, $v0` before the single `sll $v0, $a0, 16` that every path shares, the jumping path's copy of the shift
//! in its delay slot. On an SN GCC 2.8.1 N64 function (`-G0 -mips3 -O2`, 69 instructions, a recursive offset
//! lookup) the two-shift source stalled at 105 with only that `move` missing; the copy and one shared shift were 0.
//!
//! The family fires on a statement `X = E(b);` that directly precedes a label `L:`, and one or more statements
//! `X = E(a); goto L;` elsewhere in the function, where `E(a)` is `E(b)` with the one occurrence of the local `b`
//! replaced by `a`, both declared with the same type, and `a` is not read after `L`. The child writes `a = b;`, a
//! new label `L_shared:` and `X = E(a);` in place of the tail statement, and each jumping statement as
//! `goto L_shared;`: one child per `(L, b, a)`.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "tail_copy_shared_expression",
    families: &["tail_copy_shared_expression"],
    needs: &["source", "name"],
    order: 21,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "tail_copy_shared_expression";
type Text = Vec<char>;

const KEYWORDS: &[&str] = &[
    "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "int", "char", "short", "long", "unsigned",
    "signed", "void", "float", "double", "const", "volatile", "struct", "union", "sizeof", "return", "goto", "if",
    "else", "case", "default", "switch", "while", "for", "do", "break", "continue",
];

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_ascii_alphabetic()
}

fn is_ident(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric()
}

/// Every identifier token in `t` with its byte span.
fn idents(t: &str) -> Vec<(usize, usize)> {
    let b = t.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        let c = b[i] as char;
        if is_ident_start(c) && (i == 0 || !is_ident(b[i - 1] as char)) {
            let s = i;
            while i < b.len() && is_ident(b[i] as char) {
                i += 1;
            }
            // skip number suffixes like 0x1Fu: a token that starts after a digit is not an identifier
            out.push((s, i));
            continue;
        }
        if c.is_ascii_digit() {
            while i < b.len() && is_ident(b[i] as char) {
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    out
}

fn squash(t: &str) -> String {
    t.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The start of the statement that ends just before `at` (after the previous `;`, `{`, `}` or label colon).
fn statement_start(body: &str, at: usize) -> usize {
    let b = body.as_bytes();
    let mut i = at;
    while i > 0 {
        let c = b[i - 1] as char;
        if c == ';' || c == '{' || c == '}' || (c == ':' && (i < 2 || b[i - 2] != b':')) {
            break;
        }
        i -= 1;
    }
    while i < at && (b[i] as char).is_whitespace() {
        i += 1;
    }
    i
}

/// `X = E;` split into `(X, E)`, where `E` holds no other assignment.
fn assignment(stmt: &str) -> Option<(String, String)> {
    let stmt = stmt.trim().strip_suffix(';')?;
    let eq = stmt.find('=')?;
    let (lhs, rhs) = (stmt[..eq].trim(), &stmt[eq + 1..]);
    if rhs.starts_with('=') || lhs.is_empty() || !lhs.chars().all(is_ident) || !is_ident_start(lhs.chars().next()?) {
        return None;
    }
    if KEYWORDS.contains(&lhs) {
        return None;
    }
    let bare = rhs.replace("==", "").replace("!=", "").replace("<=", "").replace(">=", "");
    if bare.contains('=') || rhs.contains('{') || rhs.contains('}') || rhs.trim().is_empty() {
        return None;
    }
    Some((lhs.to_string(), rhs.trim().to_string()))
}

/// The type word written before the first declaration of `name` in `text` (`s32 name;`, `u8 name = ..`, a parameter).
fn declared_type(text: &str, name: &str) -> Option<String> {
    for (s, e) in idents(text) {
        if &text[s..e] != name {
            continue;
        }
        let after = text[e..].trim_start();
        if !after.starts_with(';') && !after.starts_with('=') && !after.starts_with(',') && !after.starts_with(')') {
            continue;
        }
        if after.starts_with("==") {
            continue;
        }
        let before = text[..s].trim_end();
        let word: String = before.chars().rev().take_while(|&c| is_ident(c)).collect::<String>().chars().rev().collect();
        if word.is_empty() || !is_ident_start(word.chars().next().unwrap()) {
            return None;
        }
        if matches!(word.as_str(), "return" | "goto" | "case" | "else") {
            return None;
        }
        return Some(word);
    }
    None
}

fn mentions(text: &str, name: &str) -> bool {
    idents(text).iter().any(|&(s, e)| &text[s..e] == name)
}

/// Every label in `body`: `(name, start, past the colon)`.
fn labels(body: &str) -> Vec<(String, usize, usize)> {
    let mut out = vec![];
    for (s, e) in idents(body) {
        let name = &body[s..e];
        if KEYWORDS.contains(&name) {
            continue;
        }
        let rest = &body[e..];
        let gap = rest.len() - rest.trim_start().len();
        let after = &rest[gap..];
        if !after.starts_with(':') || after.starts_with("::") {
            continue;
        }
        let prev = body[..s].trim_end().chars().last();
        if !matches!(prev, Some(';') | Some('{') | Some('}') | Some(':')) {
            continue;
        }
        out.push((name.to_string(), s, e + gap + 1));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if !source.iter().all(|c| c.is_ascii()) {
        return vec![];
    }
    let clean: String = part.clean.iter().collect();
    let src: String = source.iter().collect();
    let base = part.opening + 1;
    let body = &clean[base..part.end - 1];
    if !body.contains("goto") {
        return vec![];
    }
    let fname: String = name.iter().collect();
    let head_start = clean[..part.opening].rfind(&fname).unwrap_or(part.opening);
    let whole = &clean[head_start..part.end];
    let labels = labels(body);
    let mut out = vec![];
    for (label, lstart, lend) in &labels {
        let tail_end = body[..*lstart].trim_end().len();
        if !body[..tail_end].ends_with(';') {
            continue;
        }
        let tail_start = statement_start(body, tail_end - 1);
        let Some((x, e)) = assignment(&body[tail_start..tail_end]) else { continue };
        // the jumping statements: `X = E'; goto L;`
        let mut jumps: Vec<(usize, usize, String)> = vec![];
        let goto_tokens = idents(body);
        for w in goto_tokens.windows(2) {
            let ((gs, ge), (ls, le)) = (w[0], w[1]);
            if &body[gs..ge] != "goto" || &body[ls..le] != label.as_str() || body[ge..ls].trim() != "" {
                continue;
            }
            let rest = body[le..].trim_start();
            if !rest.starts_with(';') {
                continue;
            }
            let stop = le + (body[le..].len() - rest.len()) + 1;
            let before = body[..gs].trim_end();
            if !before.ends_with(';') {
                continue;
            }
            let ss = statement_start(body, before.len() - 1);
            if let Some((x2, e2)) = assignment(&body[ss..before.len()]) {
                if x2 == x {
                    jumps.push((ss, stop, e2));
                }
            }
        }
        if jumps.is_empty() {
            continue;
        }
        let tokens = idents(&e);
        for &(bs, be) in &tokens {
            let b = &e[bs..be];
            if KEYWORDS.contains(&b) || b == x || tokens.iter().filter(|&&(s, t)| &e[s..t] == b).count() != 1 {
                continue;
            }
            let (prefix, suffix) = (squash(&e[..bs]), squash(&e[be..]));
            let mut chosen: Option<String> = None;
            let mut ok = true;
            for (_, _, e2) in &jumps {
                let q = squash(e2);
                let a = q.strip_prefix(prefix.as_str()).and_then(|r| r.strip_suffix(suffix.as_str()));
                match a {
                    Some(a) if !a.is_empty() && a.chars().all(is_ident) && is_ident_start(a.chars().next().unwrap()) && a != b && a != x => {
                        if chosen.as_deref().map_or(false, |c| c != a) {
                            ok = false;
                        }
                        chosen.get_or_insert(a.to_string());
                    }
                    _ => ok = false,
                }
            }
            let Some(a) = chosen else { continue };
            if !ok || KEYWORDS.contains(&a.as_str()) {
                continue;
            }
            let (ta, tb) = (declared_type(whole, &a), declared_type(whole, b));
            if ta.is_none() || ta != tb {
                continue;
            }
            if mentions(&body[*lend..], &a) {
                continue;
            }
            let mut shared = format!("{label}_shared");
            while mentions(body, &shared) {
                shared.push('_');
            }
            let line = src[..base + tail_start].rfind('\n').map_or(0, |i| i + 1);
            let indent: String = src[line..base + tail_start].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            let new_e = format!("{}{}{}", &e[..bs], a, &e[be..]);
            let mut edits: Vec<(usize, usize, String)> = vec![(
                base + tail_start,
                base + tail_end,
                format!("{a} = {b};\n{shared}:\n{indent}{x} = {new_e};"),
            )];
            for (ss, stop, _) in &jumps {
                edits.push((base + ss, base + stop, format!("goto {shared};")));
            }
            edits.sort();
            let mut text = String::new();
            let mut at = 0;
            let mut good = true;
            for (s, t, r) in &edits {
                if *s < at {
                    good = false;
                    break;
                }
                text.push_str(&src[at..*s]);
                text.push_str(r);
                at = *t;
            }
            if !good {
                continue;
            }
            text.push_str(&src[at..]);
            let child = cs(&text);
            if !out.iter().any(|(_, t): &(Text, Text)| *t == child) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "tail_copy_shared_expression.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 f(void *p, s32 k) {
    s32 base;
    s32 result;
    s32 shifted;
    base = g(p);
    switch (k) {
    case 0:
        result = (s16)base + 30;
        break;
    default:
        shifted = (s32)((u32)base << 16);
        goto exit;
    }
done:
    shifted = (s32)((u32)result << 16);
exit:
    return shifted >> 16;
}
";

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn merges_the_two_shifts_after_a_copy() {
        let out = run(SRC);
        assert_eq!(out.len(), 1);
        let t = &out[0];
        assert!(t.contains("done:\n    base = result;\nexit_shared:\n    shifted = (s32)((u32)base << 16);\nexit:"), "{t}");
        assert!(t.contains("default:\n        goto exit_shared;\n    }"), "{t}");
        assert!(!t.contains("result << 16"), "{t}");
    }

    #[test]
    fn declines_when_the_copied_local_is_read_after_the_label() {
        let src = SRC.replace("return shifted >> 16;", "return (shifted >> 16) + base;");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn declines_different_types() {
        let src = SRC.replace("s32 result;", "u8 result;");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn declines_without_a_jumping_copy() {
        let src = SRC.replace("goto exit;", "break;");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn dispatch_answers() {
        let a = [SRC, "f"];
        assert!(dispatch("tail_copy_shared_expression.variants", &a).is_some());
        assert!(dispatch("other", &a).is_none());
    }
}
