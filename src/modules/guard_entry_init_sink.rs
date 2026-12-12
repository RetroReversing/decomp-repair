//! A constant written just above a guard, moved to the guard's first statement (`n = 32; if (p != NULL) {` ->
//! `if (p != NULL) { n = 32;`).
//!
//! An N64 entity renderer (SN64 GCC 2.7.2, 891 instructions) loads its batch counter's `li $s2, 0x20` after the
//! `beqz` of its table guard, not before it: the original set the counter only once it knew the table was there, and
//! left it unset on the skipped path (the flush after the guard then reads whatever the caller left in `$s2`). With the
//! assignment above the guard the `li` is scheduled into the entry block and every branch offset of the first loop's
//! preheader moves by one; sunk into the guard it was 265 -> 205 (together with the loop cursor written above the
//! counter, `statement_slide`). No other family moves it: the sink families either require the variable to be dead
//! after the guard (`guard_temp_sink`), a `continue` in the guard (`assignment_guard_sink`) or an overriding `if`
//! (`const_init_sink_to_branch`).
//!
//! The child changes what the skipped path reads when the variable is read after the guard; that is the point (the
//! target shows the original did it), and the judge decides whether the function had it.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, slice, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guard_entry_init_sink",
    families: &["guard_entry_init_sink"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guard_entry_init_sink";
const LIMIT: usize = 6;

type Text = Vec<char>;

/// The indentation of the first statement after the body's opening brace at `brace` (or the guard's plus four).
fn inner_indent(clean: &[char], brace: usize, fallback: &[char]) -> Text {
    let mut at = brace + 1;
    while at < clean.len() && (clean[at] == ' ' || clean[at] == '\t') {
        at += 1;
    }
    if clean.get(at) != Some(&'\n') {
        let mut own = fallback.to_vec();
        own.extend(cs("    "));
        return own;
    }
    let start = at + 1;
    let blanks: Text = clean[start..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
    if blanks.is_empty() || clean.get(start + blanks.len()) == Some(&'}') {
        let mut own = fallback.to_vec();
        own.extend(cs("    "));
        return own;
    }
    blanks
}

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let init = re(&format!(r"([ \t]*)({IDENT})\s*=(?!=)\s*(-?(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\s*;[ \t]*\n"));
    let guard = re(r"[ \t]*if\s*\(");
    let body_re = re(r"\s*\{");
    let else_re = re(r"\s*else\b");
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&init, clean, part.opening + 1, part.end) {
        let (hs, he) = span(&hit, 0);
        // a statement of its own: what precedes the indentation ends a statement or opens/closes a block
        match rstrip(slice(clean, 0, hs)).last() {
            Some(';') | Some('{') | Some('}') => {}
            _ => continue,
        }
        let indent = group(clean, &hit, 1).to_vec();
        let var = group(clean, &hit, 2).to_vec();
        let value = group(clean, &hit, 3).to_vec();
        let var_s: String = var.iter().collect();
        if ["return", "else", "case", "goto"].contains(&var_s.as_str()) {
            continue;
        }
        let Some(g) = guard.match_at(clean, he) else { continue };
        let open_paren = g[1].unwrap() - 1;
        let Some(after_cond) = close_paren(clean, open_paren) else { continue };
        let Some(body) = body_re.match_at(clean, after_cond) else { continue };
        let brace = body[1].unwrap() - 1;
        let Some(stop) = close(clean, brace, '{', '}') else { continue };
        if stop > part.end || else_re.match_at(clean, stop).is_some() {
            continue;
        }
        let word = re(&format!(r"\b{var_s}\b"));
        // the guard's test must not read the variable (it would read the value before it is set)
        if word.search(slice(clean, open_paren, after_cond), 0).is_some() {
            continue;
        }
        // the body must use it: sinking a constant nobody in the guard reads is `guard_temp_sink`'s business
        if word.search(slice(clean, brace + 1, stop - 1), 0).is_none() {
            continue;
        }
        let inner = inner_indent(clean, brace, &indent);
        let mut insertion = vec!['\n'];
        insertion.extend_from_slice(&inner);
        insertion.extend_from_slice(&var);
        insertion.extend(cs(" = "));
        insertion.extend_from_slice(&value);
        insertion.push(';');
        let candidate = edit(source, &[(hs, he, vec![]), (brace + 1, brace + 1, insertion)]);
        if candidate.as_slice() != source && !out.iter().any(|(_, t)| *t == candidate) {
            out.push((cs(FAMILY), candidate));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_entry_init_sink.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn sinks_the_counter_into_the_table_guard() {
        let src = "void f(void) {\n    u8 *table;\n    s32 n;\n    table = D_80001000;\n    n = 32;\n    if (table != NULL) {\n        e = table + 4;\n        if (n == 32) {\n            n = 0;\n        }\n    }\n    if (n <= 31) {\n        g(n);\n    }\n}\n";
        let got = run(src);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("    table = D_80001000;\n    if (table != NULL) {\n        n = 32;\n        e = table + 4;\n"), "{}", got[0]);
        assert!(!got[0].contains("    n = 32;\n    if"));
    }

    #[test]
    fn leaves_a_guard_that_tests_the_variable_or_has_an_else() {
        assert!(run("void f(void) {\n    n = 32;\n    if (n != x) {\n        g(n);\n    }\n}\n").is_empty());
        assert!(run("void f(void) {\n    n = 32;\n    if (p) {\n        g(n);\n    } else {\n        g(0);\n    }\n}\n").is_empty());
        // the guard's body never reads it
        assert!(run("void f(void) {\n    n = 32;\n    if (p) {\n        g(1);\n    }\n    g(n);\n}\n").is_empty());
        // not directly above the guard
        assert!(run("void f(void) {\n    n = 32;\n    h();\n    if (p) {\n        g(n);\n    }\n}\n").is_empty());
    }
}
