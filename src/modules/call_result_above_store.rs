//! Rust-only repair: a call's result taken into a local before the store written just above its use.
//!
//! `p->a = 0; p->b = g() % 25 + 25;` becomes `r = g(); p->a = 0; p->b = r % 25 + 25;`. The target sets no record
//! pointer before the `jal`: the plain store comes after the call and its pointer is loaded once for both stores,
//! between the division's `mult` and `mfhi`. Written in source order, the store's pointer is loaded before the call
//! and reloaded after it. The local is declared in the block when the store opens one (a block-local pseudo; a
//! function-wide one shared with other calls took a saved register and scored worse), otherwise at the function's
//! top. A 598-instruction N64 actor state function (SN64 GCC 2.8.1): 1970 -> 1605 for this step alone, then 0 with
//! `select_store_arms` and a pointer-local swap. Only a store with no call of its own moves past the call; the call's
//! arguments must not name what it stores to.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_result_above_store",
    families: &["call_result_above_store"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_result_above_store";

struct Line {
    start: usize,
    end: usize,
    text: String,
}

fn lines(clean: &[char], from: usize, to: usize) -> Vec<Line> {
    let mut out = vec![];
    let mut start = from;
    for i in from..to {
        if clean[i] == '\n' {
            out.push(Line { start, end: i, text: clean[start..i].iter().collect() });
            start = i + 1;
        }
    }
    if start < to {
        out.push(Line { start, end: to, text: clean[start..to].iter().collect() });
    }
    out
}

fn word(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn indent(text: &str) -> &str {
    &text[..text.len() - text.trim_start().len()]
}

/// `left = right;` on one line (a plain `=`): (left, right).
fn assignment(text: &str) -> Option<(String, String)> {
    let t = text.trim().strip_suffix(';')?;
    let eq = t.find('=')?;
    let (left, right) = (t[..eq].trim(), t[eq + 1..].trim());
    if left.is_empty() || right.is_empty() || right.starts_with('=') || left.ends_with(['!', '<', '>', '+', '-', '*', '/', '&', '|', '^', '%']) {
        return None;
    }
    Some((left.to_string(), right.to_string()))
}

/// Every call `name(...)` in `text`: (start, end, name) as byte offsets, the arguments balanced.
fn calls(text: &str) -> Vec<(usize, usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < chars.len() {
        if (chars[i].is_ascii_alphabetic() || chars[i] == '_') && (i == 0 || !word(chars[i - 1])) {
            let s = i;
            while i < chars.len() && word(chars[i]) {
                i += 1;
            }
            let id: String = chars[s..i].iter().collect();
            let mut k = i;
            while k < chars.len() && chars[k] == ' ' {
                k += 1;
            }
            if k < chars.len() && chars[k] == '(' && id != "sizeof" {
                let mut depth = 0;
                let mut e = k;
                while e < chars.len() {
                    match chars[e] {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    e += 1;
                }
                if e < chars.len() {
                    out.push((s, e + 1, id));
                    i = e + 1;
                    continue;
                }
            }
            continue;
        }
        i += 1;
    }
    out
}

/// The root name a store writes through (`p` of `p->a`, `g` of `g[i].x`).
fn root(left: &str) -> String {
    left.trim_start_matches(['*', '(', ' ']).chars().take_while(|&ch| word(ch)).collect()
}

fn mentions(text: &str, name: &str) -> bool {
    !name.is_empty() && {
        let chars: Vec<char> = text.chars().collect();
        let n: Vec<char> = name.chars().collect();
        (0..chars.len()).any(|i| {
            chars[i..].starts_with(&n)
                && (i == 0 || !word(chars[i - 1]))
                && (i + n.len() >= chars.len() || !word(chars[i + n.len()]))
        })
    }
}

/// The callee's declared return type, from a prototype or definition earlier in the source; None for `void` or a
/// type this rewrite does not spell.
fn return_type(source: &str, callee: &str) -> Option<String> {
    for line in source.lines() {
        let t = line.trim();
        let Some(at) = t.find(&format!("{callee}(")).or_else(|| t.find(&format!("{callee} ("))) else { continue };
        let head = t[..at].trim();
        if head.is_empty() || head.contains(['=', '(', ';', ')']) || head.starts_with("return") {
            continue;
        }
        let head = head.trim_start_matches("extern ").trim_start_matches("static ").trim();
        if head == "void" {
            return None;
        }
        if head.chars().all(|ch| word(ch) || ch == ' ' || ch == '*') {
            return Some(head.to_string());
        }
    }
    Some("s32".to_string())
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let whole: String = source.iter().collect();
    let body = lines(&part.clean, part.opening + 1, part.end.saturating_sub(1));
    let body_text: String = part.clean[part.opening + 1..part.end.saturating_sub(1)].iter().collect();
    let local = ["call_r", "call_r1", "call_r2", "call_r3"].into_iter().find(|n| !mentions(&body_text, n)).unwrap_or("call_r4");
    let rows: Vec<&Line> = body.iter().filter(|l| !l.text.trim().is_empty()).collect();
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for i in 0..rows.len().saturating_sub(1) {
        let (store, next) = (rows[i], rows[i + 1]);
        let Some((left, right)) = assignment(&store.text) else { continue };
        // A declaration with an initialiser (`s32 x = 0;`) is not a store: nothing may go above it.
        if !calls(&store.text).is_empty() || left.contains(['+', '?', ' ', '\t']) && !left.contains("->") {
            continue;
        }
        let Some((left2, right2)) = assignment(&next.text) else { continue };
        if !calls(&left2).is_empty() {
            continue;
        }
        let found = calls(&right2);
        if found.len() != 1 {
            continue;
        }
        let (s, e, callee) = &found[0];
        let rhs: Vec<char> = right2.chars().collect();
        let call: String = rhs[*s..*e].iter().collect();
        if call.trim() == right2.trim() || mentions(&call, &root(&left)) || mentions(&right, &root(&left2)) && root(&left2) == root(&right) {
            continue;
        }
        let Some(ty) = return_type(&whole, callee) else { continue };
        let rest: String = rhs[..*s].iter().chain(local.chars().collect::<Vec<_>>().iter()).chain(rhs[*e..].iter()).collect();
        let pad = indent(&store.text);
        let opens_block = i == 0 || rows[i - 1].text.trim_end().ends_with('{');
        let mut edits = vec![];
        if opens_block {
            edits.push((store.start, store.start, cs(&format!("{pad}{ty} {local} = {call};\n"))));
        } else {
            let top = part.opening + 1;
            edits.push((top, top, cs(&format!("\n    {ty} {local};"))));
            edits.push((store.start, store.start, cs(&format!("{pad}{local} = {call};\n"))));
        }
        edits.push((next.start, next.end, cs(&format!("{}{left2} = {rest};", indent(&next.text)))));
        let cand = edit(source, &edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_result_above_store.variants" => {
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
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn call_moves_above_the_store_in_its_block() {
        let src = "s32 g(void);\nvoid f(void) {\n    if (p->a-- <= 0) {\n        p->c = 0;\n        p->b = g() % 25 + 25;\n    }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(
            out[0].contains("{\n        s32 call_r = g();\n        p->c = 0;\n        p->b = call_r % 25 + 25;\n"),
            "{}",
            out[0]
        );
    }

    #[test]
    fn outside_a_block_head_the_local_goes_to_the_top() {
        let src = "u16 g(void);\nvoid f(void) {\n    h();\n    p->c = 0;\n    p->b = g() + 1;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("void f(void) {\n    u16 call_r;\n"), "{}", out[0]);
        assert!(out[0].contains("    call_r = g();\n    p->c = 0;\n    p->b = call_r + 1;\n"), "{}", out[0]);
    }

    #[test]
    fn declines_void_calls_bare_calls_and_arguments_naming_the_store() {
        assert!(run("void g(void);\nvoid f(void) {\n    h();\n    p->c = 0;\n    p->b = g() + 1;\n}\n").is_empty());
        assert!(run("s32 g(void);\nvoid f(void) {\n    h();\n    p->c = 0;\n    p->b = g();\n}\n").is_empty());
        assert!(run("s32 g(s32 *);\nvoid f(void) {\n    h();\n    p->c = 0;\n    p->b = g(p) + 1;\n}\n").is_empty());
    }
}
