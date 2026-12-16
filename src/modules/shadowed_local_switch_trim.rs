//! Rust-only repair: drop unused or completely-shadowed top-level scalar local declarations
//! together with rewriting a block-scoped equality-chain local into a `switch` statement.
//!
//! ```text
//! void f(u8 *arg0) {                        void f(u8 *arg0) {
//!     s32 mode;                                 s32 mode;
//!     s32 *obj;   // shadowed below             ...
//!     ...                                       switch (G) {
//!     {                                             case 0xC:
//!         s32 st = G;                               case 0xD:
//!         if (st == 0xC || st == 0xD) {    ->       case 0xE:
//!             ...;                                      ...;
//!             return;                                   return;
//!         }                                     }
//!     }                                         if (cond) {
//!     if (cond) {                                   s32 *obj;
//!         s32 *obj;                                 ...
//!         ...                                   }
//!     }                                     }
//! }
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, 146-instruction function `func_802A8148`, score 2 -> 0):
//! Hypothesis (unconfirmed in IDO source, which is proprietary): under IDO 7.1 `-O2`, every
//! declared local reserves a 4-byte stack home slot and the total frame size is rounded up to an
//! 8-byte boundary. When a near-match has an 8-byte excess frame (`0x40` vs `0x38`) and two extra
//! 4-byte locals (an unused shadowed outer local `s32 *obj;` and a block-scoped equality-chain
//! temporary `s32 st = D_8032AA80;`), removing either local alone leaves the frame at `0x40` and
//! shifts the active spill slot from `0x20($sp)` to `0x24($sp)`, regressing the score (2 -> 4).
//! Emitting both removals in one combined child shrinks the frame by 8 bytes (`0x40` -> `0x38`)
//! while keeping the spill slot at `0x20($sp)` (2 -> 0).
use std::collections::HashSet;

use super::csource::find;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "shadowed_local_switch_trim";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 163,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_int_literal(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return false;
    }
    let t = t.strip_prefix('-').or_else(|| t.strip_prefix('+')).unwrap_or(t);
    let t = t.trim_end_matches(['u', 'U', 'l', 'L']);
    if t.is_empty() {
        return false;
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())
    } else if t.starts_with('\'') && t.ends_with('\'') && t.len() >= 3 {
        true
    } else {
        t.bytes().all(|b| b.is_ascii_digit())
    }
}

fn has_ident_mention(s: &str, name: &str) -> bool {
    let mut from = 0;
    while let Some(pos) = s[from..].find(name) {
        let at = from + pos;
        let before = s[..at].chars().next_back();
        let after = s[at + name.len()..].chars().next();
        if !before.is_some_and(is_ident)
            && !after.is_some_and(is_ident)
            && before != Some('.')
            && !s[..at].ends_with("->")
        {
            return true;
        }
        from = at + name.len();
    }
    false
}

/// Find the matching `}` for the `{` at `open` (byte index in `s`).
fn matching_brace(s: &str, open: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.get(open) != Some(&b'{') {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open;
    let mut in_str = false;
    let mut in_chr = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if in_chr {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'\'' {
                in_chr = false;
            }
            i += 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'\'' => in_chr = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Find the matching `)` for the `(` at `open`.
fn matching_paren(s: &str, open: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.get(open) != Some(&b'(') {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Parse a plain uninitialized scalar/pointer local declaration line like `s32 *obj;` or `s32 mode;`.
/// Returns the declared variable name.
fn parse_plain_decl_name(line: &str) -> Option<String> {
    let t = line.trim();
    let body = t.strip_suffix(';')?;
    if body.is_empty()
        || body.contains(['=', ',', '[', '(', '{', '}'])
        || body.starts_with("static ")
        || body.starts_with("extern ")
        || body.starts_with("typedef ")
        || body.starts_with("return")
        || body.starts_with("goto ")
        || body.starts_with("break")
        || body.starts_with("continue")
    {
        return None;
    }
    let body = body.trim_end();
    let name_start = body
        .rfind(|c: char| !is_ident(c))
        .map_or(0, |i| i + 1);
    let var = &body[name_start..];
    if var.is_empty() || !var.as_bytes()[0].is_ascii_alphabetic() && var.as_bytes()[0] != b'_' {
        return None;
    }
    let ty = body[..name_start].trim();
    if ty.is_empty() {
        return None;
    }
    // Must look like a type prefix (not a keyword statement)
    let first_tok = ty.split_whitespace().next()?;
    if matches!(
        first_tok,
        "return" | "goto" | "break" | "continue" | "case" | "default" | "else"
    ) {
        return None;
    }
    Some(var.to_string())
}

/// Parse an initialized scalar declaration `TYPE var = EXPR;`.
fn parse_init_decl(stmt: &str) -> Option<(String, String)> {
    let body = stmt.trim().strip_suffix(';')?;
    let eq = body.find('=')?;
    // Ensure not `==`, `!=`, `<=`, `>=`
    if body.as_bytes().get(eq + 1) == Some(&b'=') {
        return None;
    }
    if eq > 0 && matches!(body.as_bytes()[eq - 1], b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'&' | b'|' | b'^') {
        return None;
    }
    let lhs = body[..eq].trim_end();
    let rhs = body[eq + 1..].trim();
    if lhs.is_empty() || rhs.is_empty() || lhs.contains(['(', ',', '[', '{', '}']) {
        return None;
    }
    let name_start = lhs
        .rfind(|c: char| !is_ident(c))
        .map_or(0, |i| i + 1);
    let var = &lhs[name_start..];
    let ty = lhs[..name_start].trim();
    if var.is_empty() || ty.is_empty() {
        return None;
    }
    if !var.as_bytes()[0].is_ascii_alphabetic() && var.as_bytes()[0] != b'_' {
        return None;
    }
    // Avoid complex calls with side effects in the initializer
    if rhs.contains("func_") {
        return None;
    }
    Some((var.to_string(), rhs.to_string()))
}

/// Check if `var` is referenced anywhere in `rest` (which starts right after the outer decl block)
/// outside any nested `{ ... }` block that redeclares `var`.
fn is_used_unshadowed(rest: &str, var: &str) -> bool {
    let bytes = rest.as_bytes();
    let mut i = 0;
    let mut shadowed_depths: Vec<usize> = vec![];
    let mut depth = 0usize;

    while i < bytes.len() {
        // Handle line by line for inner redeclarations, while tracking brace depth
        let line_end = rest[i..].find('\n').map_or(rest.len(), |p| i + p + 1);
        let line = &rest[i..line_end];

        // Check if this line at depth >= 1 redeclares `var`
        let mut is_redecl_line = false;
        if depth >= 1 {
            if let Some(dname) = parse_plain_decl_name(line) {
                if dname == var {
                    if shadowed_depths.last() != Some(&depth) {
                        shadowed_depths.push(depth);
                    }
                    is_redecl_line = true;
                }
            } else if let Some((dname, _)) = parse_init_decl(line) {
                if dname == var {
                    if shadowed_depths.last() != Some(&depth) {
                        shadowed_depths.push(depth);
                    }
                    is_redecl_line = true;
                }
            }
        }

        if !is_redecl_line && shadowed_depths.is_empty() && has_ident_mention(line, var) {
            return true;
        }

        for &b in line.as_bytes() {
            if b == b'{' {
                depth += 1;
            } else if b == b'}' {
                while shadowed_depths.last() == Some(&depth) {
                    shadowed_depths.pop();
                }
                depth = depth.saturating_sub(1);
            }
        }
        i = line_end;
    }
    false
}

/// Find unused or completely-shadowed top-level scalar declarations in the function body.
/// Returns byte spans `(line_start, line_end)` relative to `text`.
fn find_unused_outer_decls(text: &str, fn_open: usize, fn_close: usize) -> Vec<(usize, usize)> {
    let mut decls: Vec<(usize, usize, String)> = vec![];
    let mut at = text[fn_open..fn_close]
        .find('\n')
        .map_or(fn_close, |p| fn_open + p + 1);

    while at < fn_close {
        let end = text[at..fn_close]
            .find('\n')
            .map_or(fn_close, |p| at + p + 1);
        let line = &text[at..end];
        let t = line.trim();
        if t.is_empty() {
            at = end;
            continue;
        }
        if let Some(name) = parse_plain_decl_name(line) {
            decls.push((at, end, name));
            at = end;
        } else {
            break;
        }
    }

    let body_rest = &text[at..fn_close];
    let mut unused = vec![];
    for (d0, d1, name) in decls {
        if !is_used_unshadowed(body_rest, &name) {
            unused.push((d0, d1));
        }
    }
    unused
}

/// Parse an OR-chain of equality comparisons `v == C1 || v == C2 || ...` (2+ cases).
fn parse_eq_chain(cond: &str, var: &str) -> Option<Vec<String>> {
    let mut cases = vec![];
    for part in cond.split("||") {
        let mut p = part.trim();
        while p.starts_with('(') && p.ends_with(')') && matching_paren(p, 0) == Some(p.len() - 1) {
            p = p[1..p.len() - 1].trim();
        }
        let eq = p.find("==")?;
        let lhs = p[..eq].trim();
        let rhs = p[eq + 2..].trim();
        if lhs == var && is_int_literal(rhs) {
            cases.push(rhs.to_string());
        } else if rhs == var && is_int_literal(lhs) {
            cases.push(lhs.to_string());
        } else {
            return None;
        }
    }
    if cases.len() >= 2 {
        Some(cases)
    } else {
        None
    }
}

/// Check if the last non-empty line in `body` terminates control flow (`return`, `goto`, `break`).
fn ends_with_terminator(body: &str) -> bool {
    let last = body
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    last.starts_with("return") || last.starts_with("goto ") || last == "break;"
}

#[derive(Clone, Debug)]
struct SwitchRewrite {
    start: usize,
    end: usize,
    replacement: String,
}

/// Find block-scoped `{ TYPE v = EXPR; if (v == C1 || v == C2 || ...) { BODY } }` blocks
/// inside `[fn_open, fn_close]` and build `switch (EXPR) { case C1: ... BODY }` rewrites.
fn find_switch_rewrites(text: &str, fn_open: usize, fn_close: usize) -> Vec<SwitchRewrite> {
    let mut rewrites = vec![];
    let bytes = text.as_bytes();
    let mut i = fn_open + 1;

    while i < fn_close {
        if bytes[i] != b'{' {
            i += 1;
            continue;
        }
        // Only match standalone `{` blocks (not preceded by `)`, `else`, `do`, `struct`, etc. on the same line)
        let line_start = text[..i].rfind('\n').map_or(0, |p| p + 1);
        let prefix = &text[line_start..i];
        if !prefix.chars().all(|c| c.is_whitespace()) {
            i += 1;
            continue;
        }
        let Some(block_close) = matching_brace(text, i) else {
            i += 1;
            continue;
        };
        if block_close >= fn_close {
            i += 1;
            continue;
        }
        let inner = &text[i + 1..block_close];
        // Find the first semicolon (end of `TYPE v = EXPR;`)
        let Some(semi) = inner.find(';') else {
            i += 1;
            continue;
        };
        let decl_str = &inner[..=semi];
        let Some((var, expr)) = parse_init_decl(decl_str) else {
            i += 1;
            continue;
        };
        let after_decl = inner[semi + 1..].trim_start();
        let Some(after_if) = after_decl.strip_prefix("if") else {
            i += 1;
            continue;
        };
        let after_if = after_if.trim_start();
        if !after_if.starts_with('(') {
            i += 1;
            continue;
        }
        let Some(cond_close) = matching_paren(after_if, 0) else {
            i += 1;
            continue;
        };
        let cond = &after_if[1..cond_close];
        let Some(cases) = parse_eq_chain(cond, &var) else {
            i += 1;
            continue;
        };
        let after_cond = after_if[cond_close + 1..].trim_start();
        if !after_cond.starts_with('{') {
            i += 1;
            continue;
        }
        let Some(body_close) = matching_brace(after_cond, 0) else {
            i += 1;
            continue;
        };
        // Nothing after the if-body inside the enclosing `{ ... }` (and no `else`)
        if !after_cond[body_close + 1..].trim().is_empty() {
            i += 1;
            continue;
        }
        let if_body = &after_cond[1..body_close];
        if has_ident_mention(if_body, &var) {
            i += 1;
            continue;
        }

        // Build replacement `switch (EXPR) { ... }` preserving indentation
        let indent = prefix;
        let case_indent = format!("{indent}    ");
        let body_indent = format!("{indent}        ");
        let mut rep = String::new();
        rep.push_str(indent);
        rep.push_str(&format!("switch ({expr}) {{\n"));
        for c in &cases {
            rep.push_str(&format!("{case_indent}case {c}:\n"));
        }
        for bline in if_body.lines() {
            let trimmed = bline.trim();
            if trimmed.is_empty() {
                continue;
            }
            rep.push_str(&format!("{body_indent}{trimmed}\n"));
        }
        if !ends_with_terminator(if_body) {
            rep.push_str(&format!("{body_indent}break;\n"));
        }
        rep.push_str(&format!("{indent}}}"));

        rewrites.push(SwitchRewrite {
            start: line_start,
            end: block_close + 1,
            replacement: rep,
        });
        i = block_close + 1;
    }
    rewrites
}

fn apply_edits(text: &str, mut edits: Vec<(usize, usize, String)>) -> String {
    edits.sort_by_key(|(s, _, _)| *s);
    let mut out = String::with_capacity(text.len());
    let mut cur = 0;
    for (s, e, rep) in edits {
        if s < cur {
            continue;
        }
        out.push_str(&text[cur..s]);
        out.push_str(&rep);
        cur = e;
    }
    out.push_str(&text[cur..]);
    out
}

/// `(family, child)`: drop unused/shadowed top-level locals and rewrite block-scoped equality
/// chains to `switch`, offering the combined edit first so 8-byte-aligned IDO frames shrink in
/// one step.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((c0, c1)) = find(source, name) else {
        return vec![];
    };
    let text: String = source.iter().collect();
    let b0: usize = source[..c0].iter().map(|c| c.len_utf8()).sum();
    let b1: usize = b0 + source[c0..c1].iter().map(|c| c.len_utf8()).sum::<usize>();
    let Some(fn_open) = text[b0..b1].find('{').map(|p| b0 + p) else {
        return vec![];
    };
    let Some(fn_close) = matching_brace(&text, fn_open) else {
        return vec![];
    };

    let unused_decls = find_unused_outer_decls(&text, fn_open, fn_close);
    let switch_rewrites = find_switch_rewrites(&text, fn_open, fn_close);

    if unused_decls.is_empty() && switch_rewrites.is_empty() {
        return vec![];
    }

    let mut out = vec![];
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |cand: String| {
        if cand != text && seen.insert(cand.clone()) && out.len() < LIMIT {
            out.push((cs(FAMILY), cs(&cand)));
        }
    };

    // 1. Combined: drop all unused/shadowed outer locals + apply each (or all) switch rewrite(s)
    if !unused_decls.is_empty() && !switch_rewrites.is_empty() {
        let mut all_edits: Vec<(usize, usize, String)> = unused_decls
            .iter()
            .map(|&(s, e)| (s, e, String::new()))
            .collect();
        for sw in &switch_rewrites {
            all_edits.push((sw.start, sw.end, sw.replacement.clone()));
        }
        push(apply_edits(&text, all_edits));

        if switch_rewrites.len() > 1 {
            for sw in &switch_rewrites {
                let mut edits: Vec<(usize, usize, String)> = unused_decls
                    .iter()
                    .map(|&(s, e)| (s, e, String::new()))
                    .collect();
                edits.push((sw.start, sw.end, sw.replacement.clone()));
                push(apply_edits(&text, edits));
            }
        }
    }

    // 2. Switch rewrite(s) alone
    for sw in &switch_rewrites {
        push(apply_edits(
            &text,
            vec![(sw.start, sw.end, sw.replacement.clone())],
        ));
    }

    // 3. Drop unused/shadowed outer locals alone
    if !unused_decls.is_empty() {
        let edits: Vec<(usize, usize, String)> = unused_decls
            .iter()
            .map(|&(s, e)| (s, e, String::new()))
            .collect();
        push(apply_edits(&text, edits));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shadowed_local_switch_trim.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str, func: &str) -> Vec<String> {
        variants(&cs(src), &cs(func))
            .into_iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn combines_shadowed_outer_local_drop_and_switch_rewrite() {
        let src = "\
void func_802A8148(u8 *arg0)
{
    s32 mode;
    s32 a1;
    s32 *obj;

    mode = *(s32 *)(arg0 + 0x32A4);
    if (mode == 4 || mode == 8) {
        {
            s32 st = D_8032AA80;
            if (st == 0xC || st == 0xD || st == 0xE) {
                *(s32 *)(arg0 + 0x32A4) = 2;
                return;
            }
        }
        if (arg0[0x3624] != 5) {
            s32 *obj;
            obj = *(s32 **)(arg0 + 0x65FC);
            if (obj != NULL) {
                func_foo(obj);
            }
        }
    }
}
";
        let out = one(src, "func_802A8148");
        assert!(!out.is_empty());
        // First child must combine both edits
        let first = &out[0];
        assert!(
            !first.contains("    s32 *obj;\n\n"),
            "outer shadowed obj should be dropped:\n{first}"
        );
        assert!(
            first.contains("            s32 *obj;\n"),
            "inner obj must stay:\n{first}"
        );
        assert!(
            first.contains("switch (D_8032AA80) {\n"),
            "equality chain should become switch:\n{first}"
        );
        assert!(first.contains("case 0xC:\n"));
        assert!(first.contains("case 0xD:\n"));
        assert!(first.contains("case 0xE:\n"));
        assert!(
            !first.contains("break;"),
            "body ends with return, no break needed:\n{first}"
        );
    }

    #[test]
    fn adds_break_when_if_body_falls_through() {
        let src = "\
void f(u8 *arg0)
{
    {
        s32 st = D_8032AA80;
        if (st == 1 || st == 2) {
            arg0[0] = 1;
        }
    }
}
";
        let out = one(src, "f");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("switch (D_8032AA80) {\n"));
        assert!(out[0].contains("case 1:\n"));
        assert!(out[0].contains("case 2:\n"));
        assert!(out[0].contains("break;\n"));
    }

    #[test]
    fn keeps_outer_local_when_used_outside_shadowing_block() {
        let src = "\
void f(u8 *arg0)
{
    s32 *obj;

    obj = (s32 *)arg0;
    if (arg0[0]) {
        s32 *obj;
        obj = NULL;
    }
}
";
        assert!(one(src, "f").is_empty());
    }

    #[test]
    fn skips_when_temp_used_in_body_or_has_else() {
        let used_in_body = "\
void f(void)
{
    {
        s32 st = D_8032AA80;
        if (st == 1 || st == 2) {
            foo(st);
            return;
        }
    }
}
";
        assert!(one(used_in_body, "f").is_empty());

        let has_else = "\
void f(void)
{
    {
        s32 st = D_8032AA80;
        if (st == 1 || st == 2) {
            return;
        } else {
            foo();
        }
    }
}
";
        assert!(one(has_else, "f").is_empty());
    }
}
