//! Rust-only repair: peel a standalone call at the top of an infinite loop (`while (1)` / `for (;;)`),
//! turning `while (1) { f(K); body; }` into `for (f(K); ; f(K)) { body; }` (and, when `body` has no `continue;`,
//! also `f(K); while (1) { body; f(K); }`).
//!
//! Under KMC GCC 2.7.2 (`-O2 -g`), `while (1) { waitFrames(1); body; }` emits `.Lloop: jal waitFrames; addiu $a0,
//! $zero, 1; ...; j .Lloop; nop`, whereas the peeled `for (waitFrames(1); ; waitFrames(1)) { body; }` hoists
//! `addiu $a0, $zero, 1` into the preheader before `.Lloop`, leaves `.Lloop: jal waitFrames; nop`, and fills the
//! back-edge `j .Lloop` delay slot with `addiu $a0, $zero, 1`. On `func_80125F18` (N64), this took the score from
//! 2320 to 0.
//!
//! Families:
//! * `infinite_loop_first_call_peel`:
//!   - `for (call_expr; ; call_expr) { body }` (always semantically equivalent, including when `body` contains `continue;`).
//!   - `call_stmt; while (1) { body; call_stmt; }` (emitted only when `body` contains no `continue;` and the loop is at
//!     a statement boundary inside a block).
use super::aero_text::{indent_of, is_ident, match_close, skip_ws, text, trim_span};
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "infinite_loop_first_call_peel",
    families: &["infinite_loop_first_call_peel"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "infinite_loop_first_call_peel";
const LIMIT: usize = 8;

const KEYWORDS: &[&str] = &[
    "if", "while", "for", "switch", "return", "sizeof", "do", "else", "goto", "break", "continue", "case", "default",
];

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn has_word(clean: &[char], lo: usize, hi: usize, word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    let mut i = lo;
    while i + w.len() <= hi {
        if clean[i..i + w.len()] == w[..]
            && (i == 0 || !is_word_char(clean[i - 1]))
            && (i + w.len() >= clean.len() || !is_word_char(clean[i + w.len()]))
        {
            return true;
        }
        i += 1;
    }
    false
}

/// True when `pos` is at a statement boundary inside a block (not the unbraced body of `if`/`else`/`while`/`for`).
fn at_block_stmt_boundary(clean: &[char], lo: usize, pos: usize) -> bool {
    let mut i = pos;
    while i > lo && clean[i - 1].is_whitespace() {
        i -= 1;
    }
    if i == lo {
        return true;
    }
    matches!(clean[i - 1], '{' | ';' | '}' | ':')
}

/// Remove the first call statement `call_start..=semi` from the start of the loop body,
/// returning the remaining body text between `{` and `}` (preserving original comments/strings).
fn strip_first_call(source: &[char], open_brace: usize, call_start: usize, semi: usize, close_brace: usize) -> String {
    let mut cut_end = semi + 1;
    // Consume trailing horizontal spaces and a single newline if the call was on its own line.
    let mut j = cut_end;
    while j < close_brace && (source[j] == ' ' || source[j] == '\t') {
        j += 1;
    }
    if j < close_brace && source[j] == '\n' {
        cut_end = j + 1;
    }
    // Keep anything between `{` and the start of the call's line (typically `\n`).
    let mut cut_start = call_start;
    while cut_start > open_brace + 1 && (source[cut_start - 1] == ' ' || source[cut_start - 1] == '\t') {
        cut_start -= 1;
    }
    let prefix = text(source, open_brace + 1, cut_start);
    let suffix = text(source, cut_end, close_brace);
    format!("{prefix}{suffix}")
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let loop_re = re(r"\b(?:while\s*\(\s*(?:1|true)\s*\)|for\s*\(\s*;\s*;\s*\))\s*\{");
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];

    for m in finditer(&loop_re, clean, lo, hi).into_iter().take(LIMIT) {
        let loop_start = m[0].unwrap();
        let open_brace = m[1].unwrap() - 1;
        let Some(close_brace) = match_close(clean, open_brace) else { continue };
        if close_brace > hi {
            continue;
        }

        // First statement inside the loop must be a standalone call: `callee(args...);`
        let call_start = skip_ws(clean, open_brace + 1);
        if call_start >= close_brace {
            continue;
        }
        let mut callee_end = call_start;
        while callee_end < close_brace && is_word_char(clean[callee_end]) {
            callee_end += 1;
        }
        let callee = text(clean, call_start, callee_end);
        if !is_ident(&callee) || KEYWORDS.contains(&callee.as_str()) {
            continue;
        }
        let paren_open = skip_ws(clean, callee_end);
        if paren_open >= close_brace || clean[paren_open] != '(' {
            continue;
        }
        let Some(paren_close) = match_close(clean, paren_open) else { continue };
        if paren_close >= close_brace {
            continue;
        }
        let semi = skip_ws(clean, paren_close + 1);
        if semi >= close_brace || clean[semi] != ';' {
            continue;
        }

        // Remaining body must be non-empty.
        let body_first = skip_ws(clean, semi + 1);
        if body_first >= close_brace {
            continue;
        }

        let (ea, eb) = trim_span(source, call_start, paren_close + 1);
        let call_expr = text(source, ea, eb);
        let body_text = strip_first_call(source, open_brace, call_start, semi, close_brace);

        // Form 1: `for (call_expr; ; call_expr) { body }` (always safe, including with `continue;`).
        let for_form = format!("for ({call_expr}; ; {call_expr}) {{{body_text}}}");
        let mut child1: Text = source[..loop_start].to_vec();
        child1.extend(for_form.chars());
        child1.extend_from_slice(&source[close_brace + 1..]);
        if child1 != source && !seen.contains(&child1) {
            seen.push(child1.clone());
            out.push((cs(FAMILY), child1));
        }

        // Form 2: `call_stmt; while (1) { body; call_stmt; }` when there is no `continue;` in `body`
        // and the loop sits at a safe statement boundary inside a block.
        if !has_word(clean, semi + 1, close_brace, "continue") && at_block_stmt_boundary(clean, lo, loop_start) {
            let loop_ind = indent_of(source, loop_start);
            let call_ind = indent_of(source, call_start);
            let while_form = if body_text.contains('\n') {
                let body_trimmed = body_text.trim_end_matches([' ', '\t']);
                let sep = if body_trimmed.ends_with('\n') { "" } else { "\n" };
                format!("{call_expr};\n{loop_ind}while (1) {{{body_trimmed}{sep}{call_ind}{call_expr};\n{loop_ind}}}")
            } else {
                format!("{call_expr}; while (1) {{{} {call_expr}; }}", body_text.trim_end())
            };
            let mut child2: Text = source[..loop_start].to_vec();
            child2.extend(while_form.chars());
            child2.extend_from_slice(&source[close_brace + 1..]);
            if child2 != source && !seen.contains(&child2) {
                seen.push(child2.clone());
                out.push((cs(FAMILY), child2));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "infinite_loop_first_call_peel.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, fname: &str) -> Vec<String> {
        variants(&cs(src), &cs(fname)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    // func_80125F18 shape (gcc-2.7.2-kmc -O2 -g, 2320 -> 0)
    const FUNC_80125F18: &str = "\
void func_80125F18(s32 arg0) {
    while (1) {
        waitFrames(1);
        if (D_80150000 != 0) {
            break;
        }
        update_state(arg0);
    }
}
";

    #[test]
    fn peels_while_one_first_call_into_for_and_while_forms() {
        let out = run(FUNC_80125F18, "func_80125F18");
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(
            out[0],
            "\
void func_80125F18(s32 arg0) {
    for (waitFrames(1); ; waitFrames(1)) {
        if (D_80150000 != 0) {
            break;
        }
        update_state(arg0);
    }
}
"
        );
        assert_eq!(
            out[1],
            "\
void func_80125F18(s32 arg0) {
    waitFrames(1);
    while (1) {
        if (D_80150000 != 0) {
            break;
        }
        update_state(arg0);
        waitFrames(1);
    }
}
"
        );
    }

    #[test]
    fn peels_for_ever_loop() {
        let src = "\
void f(void) {
    for (;;) {
        waitFrames(2);
        if (done()) {
            return;
        }
    }
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("for (waitFrames(2); ; waitFrames(2)) {"), "{}", out[0]);
        assert!(out[1].contains("waitFrames(2);\n    while (1) {"), "{}", out[1]);
    }

    #[test]
    fn continue_in_body_only_emits_for_form() {
        let src = "\
void f(s32 x) {
    while (1) {
        waitFrames(1);
        if (x == 0) {
            continue;
        }
        break;
    }
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("for (waitFrames(1); ; waitFrames(1)) {"), "{}", out[0]);
    }

    #[test]
    fn unbraced_if_only_emits_for_form() {
        let src = "\
void f(s32 cond) {
    if (cond)
        while (1) {
            waitFrames(1);
            if (done()) break;
        }
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("for (waitFrames(1); ; waitFrames(1)) {"), "{}", out[0]);
    }

    #[test]
    fn skips_non_call_first_stmt_and_do_while() {
        let src = "\
void f(s32 x) {
    while (1) {
        x = waitFrames(1);
        if (x) break;
    }
    do {
        waitFrames(1);
    } while (1);
    while (1) {
        waitFrames(1);
    }
}
";
        assert!(run(src, "f").is_empty());
    }
}
