//! A call result chosen by an `if`/`else` (`if (c) v = f(X); else v = f(Y); g(buf, v, ...);`), written with the
//! consumer call in each arm (`if (c) g(p = buf, f(X), ...); else g(p = buf, f(Y), ...);`), the buffer's address held
//! in a pointer the later statements of the block read.
//!
//! GCC 2.7.2 keeps the two calls apart until the post-reload jump pass cross-jumps the arms' identical tails. With
//! `v` set in both arms it is a pseudo across the join, given the argument register, so the call's `$v0` is copied
//! out right after the call; with the consumer in each arm the result stays in `$v0` until the consumer's delay slot.
//! The buffer address assigned in each arm becomes one pointer kept in a saved register for the block's later use,
//! as the target computed it after the merged call. An N64 racing game's HUD function went 220 -> 0 with this edit;
//! the sink alone (no pointer) was 500. A `v = c ? K1 : K2` id instead is turned into branch-free arithmetic.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_call_result_sink",
    families: &["arm_call_result_sink"],
    needs: &["source", "name"],
    order: 421,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const IDENT: &str = r"[A-Za-z_]\w*";

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `word` replaced by `with` wherever it stands alone in `text`.
fn replace_word(text: &str, word: &str, with: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let w: Vec<char> = word.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i..].starts_with(&w)
            && (i == 0 || !is_word(chars[i - 1]))
            && chars.get(i + w.len()).map_or(true, |&c| !is_word(c))
        {
            out.push_str(with);
            i += w.len();
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name)`: (family, child) pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(open) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, open, '{', '}') else { return vec![] };
    // `{ T v; if (` ... `) v = CALL; else v = CALL; G(BUF, v, REST); }`
    let head = re(&format!(r"\{{\s*(?P<t>{IDENT}(?:\s*\*)*)\s*(?P<v>{IDENT})\s*;\s*if\s*\("));
    let arm = re(&format!(r"\s*(?P<v>{IDENT})\s*=\s*(?P<c>{IDENT}\s*\()"));
    let els = re(r"\s*;\s*else\b");
    let use_rx = re(&format!(r"\s*;\s*(?P<g>{IDENT})\s*\(\s*(?P<buf>{IDENT})\s*,\s*(?P<v>{IDENT})\s*(?P<rest>[,)])"));
    let mut out = vec![];
    for m in finditer(&head, &clean, open, end) {
        let (bs, he) = (m[0].unwrap(), m[1].unwrap());
        let v = s(group(&clean, &m, head.names["v"]));
        let Some(cc) = close_paren(&clean, he - 1) else { continue };
        let cond = s(&source[he..cc - 1]);
        let mut calls = vec![];
        let mut at = cc;
        for k in 0..2 {
            if k == 1 {
                let Some(e) = els.match_at(&clean, at) else { break };
                at = e[1].unwrap();
            }
            let Some(a) = arm.match_at(&clean, at) else { break };
            if s(group(&clean, &a, arm.names["v"])) != v {
                break;
            }
            let call_start = a[2 * arm.names["c"]].unwrap();
            let Some(call_end) = close_paren(&clean, a[1].unwrap() - 1) else { break };
            calls.push(s(&source[call_start..call_end]));
            at = call_end;
        }
        if calls.len() != 2 {
            continue;
        }
        let Some(u) = use_rx.match_at(&clean, at) else { continue };
        if s(group(&clean, &u, use_rx.names["v"])) != v {
            continue;
        }
        let g = s(group(&clean, &u, use_rx.names["g"]));
        let buf = s(group(&clean, &u, use_rx.names["buf"]));
        let rest_at = u[2 * use_rx.names["rest"]].unwrap();
        let open_paren = u[2 * use_rx.names["g"] + 1].unwrap();
        let Some(use_end) = close_paren(&clean, (open_paren..clean.len()).find(|&i| clean[i] == '(').unwrap()) else { continue };
        let rest = s(&source[rest_at..use_end]); // ", N)" or ")"
        // the block's own `}` right after the consumer's `;`
        let Some(semi) = (use_end..clean.len()).find(|&i| !clean[i].is_whitespace()) else { continue };
        if clean[semi] != ';' {
            continue;
        }
        let Some(brace) = (semi + 1..clean.len()).find(|&i| !clean[i].is_whitespace()) else { continue };
        if clean[brace] != '}' || close(&clean, bs, '{', '}') != Some(brace + 1) {
            continue;
        }
        if source[cc..use_end].iter().filter(|&&c| c == '{').count() > 0 {
            continue;
        }
        let ptr = "buf";
        let arm_call = |buf_arg: &str, call: &str| format!("{g}({buf_arg}, {call}{rest}");
        let plain = format!(
            "if ({cond}) {}; else {};",
            arm_call(&buf, &calls[0]),
            arm_call(&buf, &calls[1])
        );
        // the pointer form: the block now runs on to the end of the enclosing statement list (a `break;` or `}`)
        let mut tail_end = brace + 1;
        let mut depth = 0i64;
        let mut stop = None;
        while tail_end < end {
            match clean[tail_end] {
                '{' | '(' => depth += 1,
                ')' => depth -= 1,
                '}' => {
                    if depth == 0 {
                        stop = Some(tail_end);
                        break;
                    }
                    depth -= 1
                }
                _ => {}
            }
            if depth == 0 && clean[tail_end..].starts_with(&cs("break")) && !is_word(clean[tail_end - 1]) {
                stop = Some(tail_end);
                break;
            }
            tail_end += 1;
        }
        let ptr_child = stop.map(|stop| {
            let tail = replace_word(&s(&source[brace + 1..stop]), &buf, ptr);
            let body = format!(
                "{{ u8 *{ptr};\n            if ({cond}) {}; else {};{tail}}}\n            ",
                arm_call(&format!("{ptr} = {buf}"), &calls[0]),
                arm_call(&format!("{ptr} = {buf}"), &calls[1])
            );
            let mut t = source[..bs].to_vec();
            t.extend(body.chars());
            t.extend_from_slice(&source[stop..]);
            t
        });
        if let Some(t) = ptr_child {
            if !word_present(&source[bs..brace], ptr) {
                out.push((cs("arm_call_result_sink"), t));
            }
        }
        let mut t = source[..bs].to_vec();
        t.extend(plain.chars());
        t.extend_from_slice(&source[brace + 1..]);
        out.push((cs("arm_call_result_sink"), t));
    }
    out.truncate(8);
    out
}

fn word_present(text: &[char], word: &str) -> bool {
    replace_word(&s(text), word, "\u{1}") != s(text)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_call_result_sink.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sinks_the_consumer_into_both_arms_with_a_buffer_pointer() {
        let src = "void f(void) {\n  u8 b[8];\n  switch (k) {\n  case 6:\n    { s32 fmt;\n      if (c == 2) fmt = get(0x2C);\n      else fmt = get(0x2D);\n      out(b, fmt, n);\n    }\n    show(b);\n    break;\n  }\n}\n";
        let kids: Vec<String> = variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(kids.iter().any(|t| t.contains("if (c == 2) out(buf = b, get(0x2C), n); else out(buf = b, get(0x2D), n);")
            && t.contains("show(buf);") && t.contains("u8 *buf;")), "{kids:?}");
        assert!(kids.iter().any(|t| t.contains("if (c == 2) out(b, get(0x2C), n); else out(b, get(0x2D), n);")));
    }

    #[test]
    fn needs_the_choice_to_feed_the_next_call() {
        let src = "void f(void) {\n  { s32 v; if (c) v = g(1); else v = g(2); other(); out(b, v); }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
