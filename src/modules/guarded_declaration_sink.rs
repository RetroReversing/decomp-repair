//! Rust-only repair: a block-local declaration with a pure initializer, written just above an `if` whose body alone
//! reads it, moved to the top of that body (`s32 k = v >> 4; if (v != 0) { ... k ... }` ->
//! `if (v != 0) { s32 k = v >> 4; ... k ... }`).
//!
//! A 1064-instruction N64 HUD routine (SN GCC 2.7.2, `-G0 -mips3 -O2`) shifts a byte it has just tested in the
//! branch's delay slot (`beqz $v0, ...; srl $v0, $v0, 4`), the shifted value taking the byte's own `$v0`. With the
//! shift written above the `if`, its pseudo is set in the block before the branch, lives across it, and local-alloc
//! puts it in `$v1` with the index built from it in `$v0`: eleven register rows. Written inside the `if` it is
//! block-local to the body and the registers follow: 245 -> 205. No other family moves a declaration: the sink
//! families move assignments (`guard_temp_sink`, `guard_entry_init_sink`, `const_init_sink_to_branch`) or locals
//! declared at the top of the function (`declaration_scope_sink`).
//!
//! Offered only when it is the same program: the initializer has no call, assignment, increment or comma; the `if`
//! test is just as pure and does not read the local; the `if` has no `else`; and nothing after the `if` in the
//! enclosing block reads the local (so the value is computed only where it is read, from the same inputs).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, slice, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guarded_declaration_sink",
    families: &["guarded_declaration_sink"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guarded_declaration_sink";
const LIMIT: usize = 6;

type Text = Vec<char>;

/// No call, assignment, increment, decrement or comma: evaluating it later reads the same inputs.
fn pure(t: &[char]) -> bool {
    let s: String = t.iter().collect();
    if s.contains("++") || s.contains("--") || s.contains(',') || s.contains('{') || s.contains('}') {
        return false;
    }
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '=' {
            let prev = if i > 0 { chars[i - 1] } else { ' ' };
            let next = chars.get(i + 1).copied().unwrap_or(' ');
            if next != '=' && !"=!<>".contains(prev) {
                return false;
            }
            if "<>".contains(prev) && i >= 2 && chars[i - 2] == prev {
                return false; // <<= >>=
            }
        }
    }
    // a word followed by `(` is a call (or a macro); `sizeof` is the one keyword that may be
    let call = re(&format!(r"\b({IDENT})\s*\("));
    let mut at = 0;
    while let Some(m) = call.search(t, at) {
        let w: String = group(t, &m, 1).iter().collect();
        if !matches!(w.as_str(), "sizeof" | "if" | "while") {
            return false;
        }
        at = span(&m, 0).1;
    }
    true
}

/// The indentation of the first statement after the body's opening brace at `brace` (or `fallback` plus four).
fn inner_indent(clean: &[char], brace: usize, fallback: &[char]) -> Text {
    let mut at = brace + 1;
    while at < clean.len() && (clean[at] == ' ' || clean[at] == '\t') {
        at += 1;
    }
    let own = || {
        let mut own = fallback.to_vec();
        own.extend(cs("    "));
        own
    };
    if clean.get(at) != Some(&'\n') {
        return own();
    }
    let start = at + 1;
    let blanks: Text = clean[start..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
    if blanks.is_empty() || clean.get(start + blanks.len()) == Some(&'}') {
        return own();
    }
    blanks
}

/// The closing brace of the block that encloses `pos`.
fn enclosing_close(clean: &[char], pos: usize, lo: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = pos;
    while i > lo {
        i -= 1;
        match clean[i] {
            '}' => depth += 1,
            '{' if depth == 0 => return close(clean, i, '{', '}'),
            '{' => depth -= 1,
            _ => {}
        }
    }
    close(clean, lo, '{', '}')
}

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let decl = re(&format!(
        r"([ \t]*)((?:const\s+)?(?:unsigned\s+|signed\s+)?(?:s8|u8|s16|u16|s32|u32|int|short|char|long|f32|f64|float|double)\s+({IDENT})\s*=(?!=)\s*([^;{{}}]+?)\s*;)[ \t]*\n(?:[ \t]*\n)*"
    ));
    let guard = re(r"[ \t]*if\s*\(");
    let body_re = re(r"\s*\{");
    let else_re = re(r"\s*else\b");
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&decl, clean, part.opening + 1, part.end) {
        let (hs, he) = span(&hit, 0);
        match rstrip(slice(clean, 0, hs)).last() {
            Some(';') | Some('{') | Some('}') => {}
            _ => continue,
        }
        let indent = group(clean, &hit, 1).to_vec();
        let (ds, de) = span(&hit, 2);
        let var_s: String = group(clean, &hit, 3).iter().collect();
        if !pure(group(clean, &hit, 4)) {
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
        let cond = slice(clean, open_paren + 1, after_cond - 1);
        let word = re(&format!(r"\b{var_s}\b"));
        if !pure(cond) || word.search(cond, 0).is_some() {
            continue;
        }
        if word.search(slice(clean, brace + 1, stop - 1), 0).is_none() {
            continue;
        }
        let Some(outer) = enclosing_close(clean, hs, part.opening) else { continue };
        if outer < stop || word.search(slice(clean, stop, outer), 0).is_some() {
            continue;
        }
        let inner = inner_indent(clean, brace, &indent);
        let mut insertion = vec!['\n'];
        insertion.extend_from_slice(&inner);
        insertion.extend_from_slice(&source[ds..de]);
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
        "guarded_declaration_sink.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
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
    fn sinks_the_shift_into_the_guard_that_reads_it() {
        let src = "void f(s32 slot) {\n    s32 i;\n\n    for (i = 0; i < 5; i++) {\n        u8 item = T[slot];\n        s32 kind = item >> 4;\n\n        if (item != 0) {\n            s32 k = 2 * (slot * 4 + kind);\n            g(U[k]);\n        }\n        slot = h();\n    }\n}\n";
        let got = run(src);
        assert_eq!(got.len(), 1, "{got:#?}");
        assert!(
            got[0].contains("        u8 item = T[slot];\n        if (item != 0) {\n            s32 kind = item >> 4;\n            s32 k = 2 * (slot * 4 + kind);\n"),
            "{}",
            got[0]
        );
    }

    #[test]
    fn leaves_it_when_the_program_would_change() {
        // read by the test, after the guard, or in an else
        assert!(run("void f(void) {\n    s32 k = x >> 4;\n    if (k != 0) {\n        g(k);\n    }\n}\n").is_empty());
        assert!(run("void f(void) {\n    s32 k = x >> 4;\n    if (x != 0) {\n        g(k);\n    }\n    g(k);\n}\n").is_empty());
        assert!(run("void f(void) {\n    s32 k = x >> 4;\n    if (x != 0) {\n        g(k);\n    } else {\n        g(0);\n    }\n}\n").is_empty());
        // an initializer or a test with a call or an assignment
        assert!(run("void f(void) {\n    s32 k = h();\n    if (x != 0) {\n        g(k);\n    }\n}\n").is_empty());
        assert!(run("void f(void) {\n    s32 k = x;\n    if (h() != 0) {\n        g(k);\n    }\n}\n").is_empty());
        assert!(run("void f(void) {\n    s32 k = x;\n    if ((x = y) != 0) {\n        g(k);\n    }\n}\n").is_empty());
        // the body never reads it
        assert!(run("void f(void) {\n    s32 k = x;\n    if (x != 0) {\n        g(1);\n    }\n}\n").is_empty());
    }
}
