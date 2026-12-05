//! call_arg_deref_postinc: a pointer stepped right after a call that reads through it, folded into the call's argument
//! as `*p++`.
//!
//! A string walk in an N64 game built with KMC GCC 2.7.2 at -O1 (`for (p = buf; *p != 0; ) { putc(*p++); }`) has the
//! pointer's `addiu` scheduled before the `jal`: the increment is part of the argument expression, so it is emitted
//! before the call. Written with the step in the `for`'s third clause (`for (..; *p != 0; p++) { putc(*p); }`), or as a
//! statement after the call, the increment comes after the call and the function scores 60 with every other row right
//! (60 -> 0). No family moved a step into a call argument: `call_arg_postinc_statement` and `deref_postinc_split` go the
//! other way only.
//!
//! The rewrite is faithful when the pointer is a local of the function (the callee cannot see it), is not
//! address-taken, and the call reads it exactly once: then the value passed and the pointer's value afterwards are the
//! same. In a `for` loop the call must be the body's last statement, the body must not name the pointer elsewhere, and
//! must not `continue` (which would run the third clause without the call).
use super::integer_repair_support::{address_taken, edit, view, View, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const FAMILY: &str = "call_arg_deref_postinc";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_arg_deref_postinc",
    families: &["call_arg_deref_postinc"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const KEYWORDS: [&str; 10] = ["if", "for", "while", "switch", "return", "sizeof", "do", "else", "case", "goto"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn trim(t: &[char]) -> (usize, usize) {
    let mut a = 0;
    let mut b = t.len();
    while a < b && t[a].is_whitespace() {
        a += 1;
    }
    while b > a && t[b - 1].is_whitespace() {
        b -= 1;
    }
    (a, b)
}

/// The name a step statement or clause increments by one (`p++`, `++p`, `p += 1`), or None.
fn step_name(text: &[char]) -> Option<Text> {
    let (a, b) = trim(text);
    let t = st(&text[a..b]);
    let pattern = re(&format!(r"^(?:\+\+\s*({IDENT})|({IDENT})\s*\+\+|({IDENT})\s*\+=\s*1)$"));
    let chars = cs(&t);
    let m = pattern.search(&chars, 0)?;
    for k in 1..=3 {
        if let (Some(s), Some(e)) = (m[2 * k], m[2 * k + 1]) {
            return Some(chars[s..e].to_vec());
        }
    }
    None
}

/// How often `name` occurs as a whole word in `text`.
fn word_count(text: &[char], name: &[char]) -> usize {
    re(&format!(r"\b{}\b", st(&escape(name)))).find_all(text).len()
}

/// The pointer is one of the function's own (a parameter or a local declared as a pointer) and never address-taken.
fn local_pointer(part: &View, name: &[char]) -> bool {
    let head_from = part.clean[..part.opening].iter().rposition(|&c| c == '(').unwrap_or(0);
    let region = &part.clean[head_from..part.end];
    let declared = re(&format!(r"\w\s*\*+\s*(?:const\s+)?{}\s*[;=,)\[]", st(&escape(name)))).search(region, 0).is_some();
    declared && !address_taken(part.body(), name)
}

/// Start of the single `*name` read inside the call statement `call` (absolute offsets), when it is a plain read in an
/// argument (after `(`, `,` or a cast's `)`), not already stepped or indexed.
fn deref_site(clean: &[char], call: (usize, usize), name: &[char]) -> Option<(usize, usize)> {
    let text = &clean[call.0..call.1];
    if word_count(text, name) != 1 {
        return None;
    }
    let pattern = re(&format!(r"([(,)])\s*\*\s*({})\b(?!\s*(?:\+\+|--|\[|->|\.|=[^=]))", st(&escape(name))));
    let hits = finditer(&pattern, text, 0, text.len());
    if hits.len() != 1 {
        return None;
    }
    let m = &hits[0];
    Some((call.0 + m[4].unwrap(), call.0 + m[5].unwrap()))
}

/// The statement `[start, stop)` is a plain call `f(...);` (optionally `x = f(...);`) with its argument list's
/// parentheses; returns the span of the argument list.
fn call_statement(clean: &[char], start: usize, stop: usize) -> Option<(usize, usize)> {
    let pattern = re(&format!(r"^\s*(?:{IDENT}\s*=\s*)?({IDENT})\s*\("));
    let text = &clean[start..stop];
    let m = pattern.search(text, 0)?;
    let callee = &text[m[2].unwrap()..m[3].unwrap()];
    if KEYWORDS.iter().any(|k| cs(k) == callee) {
        return None;
    }
    let open = start + m[1].unwrap() - 1;
    let shut = close_paren(clean, open)? - 1;
    let rest: String = clean[shut + 1..stop].iter().collect();
    if rest.trim() != ";" {
        return None;
    }
    Some((open, shut + 1))
}

fn fold(source: &[char], part: &View, site: (usize, usize), step: (usize, usize)) -> Text {
    let mut repl: Text = source[site.0..site.1].to_vec();
    repl.extend_from_slice(&cs("++"));
    let edits: Vec<Edit> = vec![(site.0, site.1, repl), (step.0, step.1, vec![])];
    let _ = part;
    edit(source, &edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |text: Text, out: &mut Vec<(Text, Text)>| {
        if text != source && !out.iter().any(|(_, t)| *t == text) && out.len() < LIMIT {
            out.push((cs(FAMILY), text));
        }
    };

    // A `for` whose third clause steps the pointer and whose body ends with the call reading it.
    for m in finditer(&re(r"\bfor\s*\("), clean, part.opening, part.end) {
        let open = m[1].unwrap() - 1;
        let Some(past) = close_paren(clean, open) else { continue };
        let shut = past - 1; // close_paren answers one past the `)`
        let header = &clean[open + 1..shut];
        let semis: Vec<usize> = header.iter().enumerate().filter(|(_, &c)| c == ';').map(|(i, _)| i).collect();
        if semis.len() != 2 {
            continue;
        }
        let step_span = (open + 1 + semis[1] + 1, shut);
        let Some(pointer) = step_name(&clean[step_span.0..step_span.1]) else { continue };
        if !local_pointer(&part, &pointer) {
            continue;
        }
        // the body: a braced block, or one statement
        let mut at = shut + 1;
        while at < part.end && clean[at].is_whitespace() {
            at += 1;
        }
        let (body_start, body_stop, last_stop) = if clean.get(at) == Some(&'{') {
            let Some(past) = close(clean, at, '{', '}') else { continue };
            (at + 1, past - 1, past)
        } else {
            let Some(semi) = (at..part.end).find(|&k| clean[k] == ';') else { continue };
            (at, semi + 1, semi + 1)
        };
        let body = &clean[body_start..body_stop];
        if re(r"\bcontinue\b").search(body, 0).is_some() || word_count(body, &pointer) != 1 {
            continue;
        }
        // the last statement of the body
        let (_, b) = trim(body);
        if b == 0 || body[b - 1] != ';' {
            continue;
        }
        let last_end = body_start + b;
        let mut depth = 0i64;
        let mut start = body_start;
        for k in (body_start..last_end - 1).rev() {
            match clean[k] {
                ')' | ']' => depth += 1,
                '(' | '[' => depth -= 1,
                ';' | '{' | '}' if depth == 0 => {
                    start = k + 1;
                    break;
                }
                _ => {}
            }
        }
        let _ = last_stop;
        let Some(call) = call_statement(clean, start, last_end) else { continue };
        let Some(site) = deref_site(clean, call, &pointer) else { continue };
        let (a, b) = trim(&clean[step_span.0..step_span.1]);
        push(fold(source, &part, site, (step_span.0 + a, step_span.0 + b)), &mut out);
    }

    // A call statement followed directly by the pointer's step statement.
    let pair = re(&format!(
        r"(?<=[;{{}}])(\s*)((?:{IDENT}\s*=\s*)?{IDENT}\s*\([^;{{}}]*\)\s*;)(\s*)((?:\+\+\s*{IDENT}|{IDENT}\s*\+\+|{IDENT}\s*\+=\s*1)\s*;)"
    ));
    for m in finditer(&pair, clean, part.opening, part.end) {
        let call_span = (m[4].unwrap(), m[5].unwrap());
        let step_text = &clean[m[8].unwrap()..m[9].unwrap() - 1];
        let Some(pointer) = step_name(step_text) else { continue };
        if !local_pointer(&part, &pointer) {
            continue;
        }
        let Some(call) = call_statement(clean, call_span.0, call_span.1) else { continue };
        let Some(site) = deref_site(clean, call, &pointer) else { continue };
        // drop the step statement with the whitespace before it
        push(fold(source, &part, site, (m[6].unwrap(), m[9].unwrap())), &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_arg_deref_postinc.variants" => {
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
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn folds_the_for_step_into_the_call_argument() {
        let src = "void g(s32);\nvoid f(char *buf) {\n    char *p;\n    for (p = buf; *p != 0; p++) { g(*p); }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("for (p = buf; *p != 0; ) { g(*p++); }"), "{}", out[0]);
    }

    #[test]
    fn folds_a_cast_read_and_a_step_statement() {
        let src = "void g(s32);\nvoid f(u8 *p) {\n    while (*p) {\n        g((s8) *p);\n        p += 1;\n    }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("g((s8) *p++);\n    }"), "{}", out[0]);
    }

    #[test]
    fn leaves_globals_extra_uses_and_continue_alone() {
        // a global pointer: the callee may read it
        assert!(run("extern char *gp;\nvoid g(s32);\nvoid f(void) {\n    g(*gp);\n    gp++;\n}\n").is_empty());
        // the body names the pointer again
        assert!(run("void g(s32);\nvoid f(char *p) {\n    for (; *p; p++) { g(*p); h(p); }\n}\n").is_empty());
        // continue would skip the call but run the step
        assert!(run("void g(s32);\nvoid f(char *p) {\n    for (; *p; p++) { if (*p == 1) continue; g(*p); }\n}\n").is_empty());
        // the call reads it twice
        assert!(run("void g(s32, s32);\nvoid f(char *p) {\n    g(*p, *p);\n    p++;\n}\n").is_empty());
    }
}
