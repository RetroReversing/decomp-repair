//! Rust-only repair: an `if` whose body is one braced statement, written without the braces.
//!
//! ```text
//! if (t < zero) {                         if (t < zero) t = zero;
//!     t = zero;                     ->
//! }
//! ```
//!
//! The braces are not free in GCC 2.7.2 (SN64 and KMC): every compound statement opens a binding contour, and its
//! notes take insn UIDs. Inside a loop, `expand_expr` drops its subtargets while `preserve_subexpressions_p()` holds,
//! which at -O1 (no `-fexpensive-optimizations`) is `INSN_UID (last insn) - INSN_UID (loop start) < n_non_fixed_regs * 3`.
//! So the number of UIDs spent before a statement late in a long loop body decides whether `row * 3 + j * 0xAB`
//! keeps `row * 3` in a temporary of its own (which loop.c then hoists, savings 2) or builds it in the assigned
//! variable (savings 1, "not desirable", recomputed every iteration). A 173-instruction N64 vertex-shading loop
//! (SN GCC 2.7.2, `-G0 -mips3 -O1`) lost the hoist when a clamp gained a copy (`red2 = red;`) and took it back,
//! exact, with its four one-statement clamps written without braces; hoisting the block's declarations was the
//! other way to the same UIDs.
//!
//! Read: `if (COND) { STATEMENT; }` with no `else`, the body one plain statement (no nested block, `if`, loop, label
//! or `case`). Offered: every such `if` unbraced at once, then each alone (at most `LIMIT`).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "if_body_unbrace",
    families: &["if_body_unbrace"],
    needs: &["source", "name"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "if_body_unbrace";
const LIMIT: usize = 8;

type Text = Vec<char>;
type Edit = (usize, usize, Text);

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn skip_space(t: &[char], mut i: usize, hi: usize) -> usize {
    while i < hi && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The edits that unbrace each one-statement `if` body of the function `name`, in source order.
fn unbraces(source: &[char], name: &[char]) -> Vec<Edit> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let head = re(r"(?<![\w.>])if\s*\(");
    let nested = re(r"(?<![\w.>])(?:if|else|for|while|do|switch|case|default|goto)\b|^\s*\w+\s*:(?!:)");
    let mut out: Vec<Edit> = vec![];
    let mut pos = lo;
    while let Some(m) = head.search(clean, pos) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        if a >= hi {
            break;
        }
        pos = b;
        let Some(cond_end) = close(clean, b - 1, '(', ')') else { continue };
        let open = skip_space(clean, cond_end, hi);
        if open >= hi || clean[open] != '{' {
            continue;
        }
        let Some(after) = close(clean, open, '{', '}') else { continue };
        if after > hi + 1 {
            continue;
        }
        let inner = &clean[open + 1..after - 1];
        let text = s(inner);
        let body = text.trim();
        if body.is_empty() || !body.ends_with(';') || body[..body.len() - 1].contains(';') || body.contains('{') || body.contains('}') {
            continue;
        }
        if nested.search(&cs(body), 0).is_some() {
            continue;
        }
        // `if (c) { s; } else ...`: left alone (an unbraced body before `else` reads the same, but keep to the plain shape)
        let next = skip_space(clean, after, clean.len());
        if clean[next..].starts_with(&cs("else")) && clean.get(next + 4).is_none_or(|c| !(c.is_alphanumeric() || *c == '_')) {
            continue;
        }
        let original: String = source[open + 1..after - 1].iter().collect();
        out.push((cond_end, after, cs(&format!(" {}", original.trim()))));
    }
    out
}

/// The function with every one-statement `if` body unbraced, `None` when there is none.
pub fn unbrace_all(source: &[char], name: &[char]) -> Option<Text> {
    let all = unbraces(source, name);
    if all.is_empty() {
        return None;
    }
    Some(edit(source, &all))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let all = unbraces(source, name);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |text: Text, out: &mut Vec<(Text, Text)>| {
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((cs(FAMILY), text));
        }
    };
    if all.is_empty() {
        return out;
    }
    push(edit(source, &all), &mut out);
    if all.len() > 1 {
        for e in all.iter().take(LIMIT) {
            push(edit(source, std::slice::from_ref(e)), &mut out);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "if_body_unbrace.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void) {\n    s32 i;\n    f32 t;\n    i = 0;\n    do {\n        t = g(i);\n        if (t < 0.0f) {\n            t = 0.0f;\n        }\n        if (h(i) >= 0x100) { v = 0xFF; }\n        if (i == 3) {\n            k = 1;\n        } else {\n            k = 2;\n        }\n        if (i == 4) {\n            if (t) { k = 3; }\n        }\n        out[i] = t;\n        i++;\n    } while (i != 9);\n}\n";

    #[test]
    fn unbraces_one_statement_bodies_together_then_each() {
        let res = variants(&cs(SRC), &cs("f"));
        let texts: Vec<String> = res.iter().map(|(_, t)| s(t)).collect();
        assert_eq!(texts.len(), 4, "{texts:#?}");
        let all = &texts[0];
        assert!(all.contains("        if (t < 0.0f) t = 0.0f;\n"), "{all}");
        assert!(all.contains("        if (h(i) >= 0x100) v = 0xFF;\n"), "{all}");
        assert!(all.contains("            if (t) k = 3;\n"), "{all}");
        // an `if` with an `else` and an `if` whose body is another `if` keep their braces
        assert!(all.contains("if (i == 3) {\n            k = 1;\n        } else {"), "{all}");
        assert!(all.contains("if (i == 4) {\n"), "{all}");
        assert!(texts[1].contains("if (t < 0.0f) t = 0.0f;") && texts[1].contains("if (h(i) >= 0x100) { v = 0xFF; }"));
        assert!(texts[2].contains("if (h(i) >= 0x100) v = 0xFF;") && texts[2].contains("if (t < 0.0f) {\n"));
    }

    #[test]
    fn nothing_to_unbrace() {
        assert!(variants(&cs("void f(void) {\n    if (a) b = 1;\n}\n"), &cs("f")).is_empty());
        assert!(unbrace_all(&cs("void f(void) {\n    if (a) b = 1;\n}\n"), &cs("f")).is_none());
    }
}
