//! Rust-only repair: flatten a loop's outer guard `if (guard) { if (x == K) ... else ... }`
//! (or `if (guard) { switch (x) ... }`) into `if (!guard) { continue; } switch (x) { case K: ... break; default: ... }`.
//!
//! Under IDO 7.1 (`-O2 -mips2`), a loop with a nested `if (guard) { if (x == K) ... else ... }` or
//! `if (guard) { switch (x) ... }` hoists the loop bound constant (e.g. `6` -> `$s3`) before the
//! inner comparison constant (`1` -> `$s2`). Flattening the outer guard to `if (!guard) { continue; }`
//! followed by a top-level `switch (x) { case K: ... break; default: ... }` inside a `for` loop
//! causes IDO 7.1 to hoist `K` into `$s3` first and the loop bound into `$s2` second.
//!
//! Also handles counted `do { if (guard) { ... } step... } while (i != limit);` loops (where `i = 0;`
//! and optionally `limit = N;` precede the loop) by lifting them into a `for (i = 0; i < N; step...)`
//! loop with the flattened `continue` + `switch` body in one combined child.
//!
//! On `aero-fighters-assaul` `func_80223E48` (48 insns, `ido-7.1 -O2 -mips2`), this closes both
//! the saved best (`do`/`while` with `limit = 6`, score 20 -> 0) and the natural `for` loop
//! (score 30 -> 0) in a single child.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

type Text = Vec<char>;
const FAMILY: &str = "loop_guard_continue_switch";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 92,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(chars: &[char]) -> String {
    chars.iter().collect()
}

fn match_delim(chars: &[char], open_idx: usize, open_ch: char, close_ch: char) -> Option<usize> {
    if chars.get(open_idx) != Some(&open_ch) {
        return None;
    }
    let mut depth = 0usize;
    for (idx, &ch) in chars.iter().enumerate().skip(open_idx) {
        if ch == open_ch {
            depth += 1;
        } else if ch == close_ch {
            depth -= 1;
            if depth == 0 {
                return Some(idx);
            }
        }
    }
    None
}

fn skip_ws(chars: &[char], mut i: usize) -> usize {
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    i
}

fn starts_with_word(chars: &[char], i: usize, word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    if i + w.len() > chars.len() {
        return false;
    }
    if chars[i..i + w.len()] != w[..] {
        return false;
    }
    let before_ok = i == 0 || !(chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
    let after = i + w.len();
    let after_ok = after == chars.len() || !(chars[after].is_alphanumeric() || chars[after] == '_');
    before_ok && after_ok
}

fn negate_cond(cond: &str) -> String {
    let c = cond.trim();
    if let Some(rest) = c.strip_prefix('!') {
        let r = rest.trim();
        if r.starts_with('(') && r.ends_with(')') {
            let inner: Vec<char> = r.chars().collect();
            if match_delim(&inner, 0, '(', ')') == Some(inner.len() - 1) {
                return r[1..r.len() - 1].trim().to_string();
            }
        }
        return r.to_string();
    }
    // Simple top-level `lhs != 0` / `lhs == 0` without `&&` or `||`.
    if !c.contains("&&") && !c.contains("||") {
        if let Some(pos) = c.find("!=") {
            let lhs = c[..pos].trim();
            let rhs = c[pos + 2..].trim();
            return format!("{lhs} == {rhs}");
        }
        if let Some(pos) = c.find("==") {
            let lhs = c[..pos].trim();
            let rhs = c[pos + 2..].trim();
            return format!("{lhs} != {rhs}");
        }
    }
    format!("!({c})")
}

fn is_number_literal(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return false;
    }
    let pat = re_m(&format!(r"^-?{NUMBER}[uUlL]*$"));
    pat.search(&cs(t), 0).is_some()
}

/// Parse `if (cond) { body }` starting at `start` (skipping leading whitespace).
/// Returns `(cond_str, body_str, end_after_rbrace)`.
fn parse_if_block(clean: &[char], raw: &[char], start: usize) -> Option<(String, String, usize)> {
    let i = skip_ws(clean, start);
    if !starts_with_word(clean, i, "if") {
        return None;
    }
    let lparen = skip_ws(clean, i + 2);
    let rparen = match_delim(clean, lparen, '(', ')')?;
    let lbrace = skip_ws(clean, rparen + 1);
    let rbrace = match_delim(clean, lbrace, '{', '}')?;
    let cond = st(&raw[lparen + 1..rparen]).trim().to_string();
    let body = st(&raw[lbrace + 1..rbrace]);
    Some((cond, body, rbrace + 1))
}

/// Given the interior of the outer `if (guard) { ... }`, try to convert it into a `switch`
/// statement string. Supports:
/// - `if (expr == K) { then_body } else { else_body }` (also `K == expr`, `!=`)
/// - an existing `switch (expr) { ... }`
fn inner_to_switch(clean: &[char], raw: &[char], start: usize, end: usize) -> Option<String> {
    let i = skip_ws(clean, start);
    if i >= end {
        return None;
    }
    if starts_with_word(clean, i, "switch") {
        let lparen = skip_ws(clean, i + 6);
        let rparen = match_delim(clean, lparen, '(', ')')?;
        let lbrace = skip_ws(clean, rparen + 1);
        let rbrace = match_delim(clean, lbrace, '{', '}')?;
        if skip_ws(clean, rbrace + 1) != skip_ws(clean, end) && skip_ws(clean, rbrace + 1) < end {
            return None;
        }
        return Some(st(&raw[i..=rbrace]));
    }
    let (cond, then_body, after_then) = parse_if_block(clean, raw, i)?;
    let else_pos = skip_ws(clean, after_then);
    if else_pos >= end || !starts_with_word(clean, else_pos, "else") {
        return None;
    }
    let else_lbrace = skip_ws(clean, else_pos + 4);
    let else_rbrace = match_delim(clean, else_lbrace, '{', '}')?;
    if skip_ws(clean, else_rbrace + 1) < end {
        return None;
    }
    let else_body = st(&raw[else_lbrace + 1..else_rbrace]);

    if cond.contains("&&") || cond.contains("||") {
        return None;
    }
    let (is_ne, lhs, rhs) = if let Some(pos) = cond.find("==") {
        (false, cond[..pos].trim(), cond[pos + 2..].trim())
    } else if let Some(pos) = cond.find("!=") {
        (true, cond[..pos].trim(), cond[pos + 2..].trim())
    } else {
        return None;
    };
    let (expr, k) = if is_number_literal(rhs) && !is_number_literal(lhs) {
        (lhs, rhs)
    } else if is_number_literal(lhs) && !is_number_literal(rhs) {
        (rhs, lhs)
    } else {
        return None;
    };
    let (case_body, default_body) = if is_ne {
        (else_body.trim(), then_body.trim())
    } else {
        (then_body.trim(), else_body.trim())
    };
    let needs_break = !case_body.ends_with("break;") && !case_body.ends_with("continue;");
    let break_line = if needs_break { "\n                break;" } else { "" };
    Some(format!(
        "switch ({expr}) {{\n            case {k}:\n                {case_body}{break_line}\n            default:\n                {default_body}\n        }}"
    ))
}

fn rewrite_for_loops(
    source: &[char],
    body_clean: &[char],
    body_raw: &[char],
    at: usize,
    out: &mut Vec<(Text, Text)>,
    seen: &mut HashSet<Text>,
) {
    let fam = cs(FAMILY);
    let mut i = 0;
    while i < body_clean.len() {
        if starts_with_word(body_clean, i, "for") {
            let lparen = skip_ws(body_clean, i + 3);
            if let Some(rparen) = match_delim(body_clean, lparen, '(', ')') {
                let lbrace = skip_ws(body_clean, rparen + 1);
                if let Some(rbrace) = match_delim(body_clean, lbrace, '{', '}') {
                    // Check if the loop body is a single `if (guard) { inner }`.
                    let inner_start = skip_ws(body_clean, lbrace + 1);
                    if let Some((guard, _, after_guard)) =
                        parse_if_block(body_clean, body_raw, inner_start)
                    {
                        if skip_ws(body_clean, after_guard) == rbrace {
                            let guard_lparen = skip_ws(body_clean, inner_start + 2);
                            if let Some(guard_rparen) =
                                match_delim(body_clean, guard_lparen, '(', ')')
                            {
                                let guard_lbrace = skip_ws(body_clean, guard_rparen + 1);
                                if let Some(guard_rbrace) =
                                    match_delim(body_clean, guard_lbrace, '{', '}')
                                {
                                    if let Some(sw) = inner_to_switch(
                                        body_clean,
                                        body_raw,
                                        guard_lbrace + 1,
                                        guard_rbrace,
                                    ) {
                                        let neg = negate_cond(&guard);
                                        let repl = format!(
                                            "\n        if ({neg}) {{\n            continue;\n        }}\n        {sw}\n    "
                                        );
                                        let cand = edit(
                                            source,
                                            &[(at + lbrace + 1, at + rbrace, cs(&repl))],
                                        );
                                        if cand != source && seen.insert(cand.clone()) {
                                            out.push((fam.clone(), cand));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
}

fn count_ident(text: &[char], ident: &str) -> usize {
    let pat = re_m(&format!(r"\b{ident}\b"));
    pat.find_all(text).len()
}

fn rewrite_counted_do_loops(
    source: &[char],
    body_clean: &[char],
    body_raw: &[char],
    at: usize,
    out: &mut Vec<(Text, Text)>,
    seen: &mut HashSet<Text>,
) {
    let fam = cs(FAMILY);
    let while_pat = re_m(&format!(
        r"^\s*while\s*\(\s*(?P<idx>{IDENT})\s*(?P<op>!=|<)\s*(?P<bound>{IDENT}|{NUMBER})\s*\)\s*;"
    ));
    let mut i = 0;
    while i < body_clean.len() {
        if starts_with_word(body_clean, i, "do") {
            let lbrace = skip_ws(body_clean, i + 2);
            if let Some(rbrace) = match_delim(body_clean, lbrace, '{', '}') {
                let tail = &body_clean[rbrace + 1..];
                if let Some(hit) = while_pat.search(tail, 0) {
                    let (_, w_end) = span(&hit, 0);
                    let loop_end = rbrace + 1 + w_end;
                    let idx = st(group(tail, &hit, while_pat.names["idx"]));
                    let bound = st(group(tail, &hit, while_pat.names["bound"]));

                    let inner_start = skip_ws(body_clean, lbrace + 1);
                    if let Some((guard, _, after_guard)) =
                        parse_if_block(body_clean, body_raw, inner_start)
                    {
                        let step_slice = st(&body_raw[after_guard..rbrace]);
                        let steps: Vec<String> = step_slice
                            .split(';')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        // Require at least one step statement and simple expression statements (no nested braces/keywords).
                        let steps_ok = !steps.is_empty()
                            && steps.iter().all(|s| {
                                !s.contains('{')
                                    && !s.contains('}')
                                    && !s.starts_with("if")
                                    && !s.starts_with("return")
                            });
                        if steps_ok {
                            let guard_lparen = skip_ws(body_clean, inner_start + 2);
                            if let Some(guard_rparen) =
                                match_delim(body_clean, guard_lparen, '(', ')')
                            {
                                let guard_lbrace = skip_ws(body_clean, guard_rparen + 1);
                                if let Some(guard_rbrace) =
                                    match_delim(body_clean, guard_lbrace, '{', '}')
                                {
                                    if let Some(sw) = inner_to_switch(
                                        body_clean,
                                        body_raw,
                                        guard_lbrace + 1,
                                        guard_rbrace,
                                    ) {
                                        // Check for preceding `idx = 0;` and optional `bound = N;` assignments.
                                        let prefix = &body_clean[..i];
                                        let init_pat = re_m(&format!(
                                            r"(?P<stmt>\b{idx}\s*=\s*(?P<init>{NUMBER})\s*;)\s*(?:{bound}\s*=\s*(?P<bval>{NUMBER})\s*;\s*)?$"
                                        ));
                                        let mut edits: Vec<(usize, usize, Text)> = Vec::new();
                                        let mut init_val = None;
                                        let mut resolved_bound = bound.clone();
                                        let mut drop_bound_var = false;
                                        let mut replace_start = i;

                                        if let Some(ihit) = init_pat.search(prefix, 0) {
                                            let (s, _) = span(&ihit, 0);
                                            replace_start = s;
                                            init_val = Some(st(group(
                                                prefix,
                                                &ihit,
                                                init_pat.names["init"],
                                            )));
                                            let bval = st(group(
                                                prefix,
                                                &ihit,
                                                init_pat.names["bval"],
                                            ));
                                            if !bval.is_empty() {
                                                // Only inline `bound` if it's only referenced in its decl, this init, and the while condition.
                                                if !is_number_literal(&bound)
                                                    && count_ident(body_clean, &bound) <= 3
                                                {
                                                    resolved_bound = bval;
                                                    drop_bound_var = true;
                                                }
                                            }
                                        }

                                        if drop_bound_var {
                                            let decl_pat = re_m(&format!(
                                                r"[ \t]*(?:s32|u32|int)\s+{bound}\s*;\s*\n?"
                                            ));
                                            if let Some(dhit) = decl_pat.search(body_clean, 0) {
                                                let (ds, de) = span(&dhit, 0);
                                                if de <= replace_start {
                                                    edits.push((at + ds, at + de, vec![]));
                                                }
                                            }
                                        }

                                        let init_part = match init_val {
                                            Some(v) => format!("{idx} = {v}"),
                                            None => String::new(),
                                        };
                                        let step_part = steps.join(", ");
                                        let neg = negate_cond(&guard);
                                        let for_str = format!(
                                            "for ({init_part}; {idx} < {resolved_bound}; {step_part}) {{\n        if ({neg}) {{\n            continue;\n        }}\n        {sw}\n    }}"
                                        );
                                        edits.push((at + replace_start, at + loop_end, cs(&for_str)));
                                        let cand = edit(source, &edits);
                                        if cand != source && seen.insert(cand.clone()) {
                                            out.push((fam.clone(), cand));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body_clean = part.body();
    let at = part.opening + 1;
    let body_raw = &source[at..at + body_clean.len()];

    let mut out: Vec<(Text, Text)> = Vec::new();
    let mut seen: HashSet<Text> = HashSet::new();

    rewrite_for_loops(source, body_clean, body_raw, at, &mut out, &mut seen);
    rewrite_counted_do_loops(source, body_clean, body_raw, at, &mut out, &mut seen);

    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_guard_continue_switch.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(_, t)| st(&t))
            .collect()
    }

    #[test]
    fn rewrites_for_loop_guard_and_single_eq_if_else() {
        let src = "\
s32 func_80223E48(void) {
    char *p;
    s32 i;

    p = gChannelRecords;
    for (i = 0; i < 6; i++, p += 0x1C) {
        if (p[0x18] != 0) {
            if (p[0] == 1) {
                if (func_80223F08(i) == 0) {
                    return 0;
                }
            } else {
                func_80231A24(sUnknownControllerMsg, i);
                return 0;
            }
        }
    }
    return 1;
}
";
        let out = run(src, "func_80223E48");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("if (p[0x18] == 0)"), "{}", out[0]);
        assert!(out[0].contains("continue;"), "{}", out[0]);
        assert!(out[0].contains("switch (p[0])"), "{}", out[0]);
        assert!(out[0].contains("case 1:"), "{}", out[0]);
        assert!(out[0].contains("break;"), "{}", out[0]);
        assert!(out[0].contains("default:"), "{}", out[0]);
    }

    #[test]
    fn rewrites_counted_do_while_with_limit_into_for_continue_switch() {
        let src = "\
s32 func_80223E48(void) {
    char *p;
    s32 i;
    s32 limit;

    if (gControllerConnectedMask == 0) {
        func_80231A24(sIOUpdateControllerErrorMsg);
        return 1;
    }
    p = gChannelRecords;
    i = 0;
    limit = 6;
    do {
        if (p[0x18] != 0) {
            if (p[0] == 1) {
                if (func_80223F08(i) == 0) {
                    return 0;
                }
            } else {
                func_80231A24(sUnknownControllerMsg, i);
                return 0;
            }
        }
        i++;
        p += 0x1C;
    } while (i != limit);
    return 1;
}
";
        let out = run(src, "func_80223E48");
        assert_eq!(out.len(), 1);
        assert!(
            out[0].contains("for (i = 0; i < 6; i++, p += 0x1C)"),
            "{}",
            out[0]
        );
        assert!(!out[0].contains("s32 limit;"), "{}", out[0]);
        assert!(out[0].contains("if (p[0x18] == 0)"), "{}", out[0]);
        assert!(out[0].contains("continue;"), "{}", out[0]);
        assert!(out[0].contains("switch (p[0])"), "{}", out[0]);
    }

    #[test]
    fn a_counted_do_while_without_a_limit_assignment_does_not_panic() {
        // An error report: the init pattern's optional `bound = N;` group didn't take part, and reading it panicked
        // (loop_guard_continue_switch.rs:333).
        let src = "\
s32 func_80223E48(void) {
    char *p;
    s32 i;

    p = gChannelRecords;
    i = 0;
    do {
        if (p[0x18] != 0) {
            if (p[0] == 1) {
                if (func_80223F08(i) == 0) {
                    return 0;
                }
            } else {
                func_80231A24(sUnknownControllerMsg, i);
                return 0;
            }
        }
        i++;
        p += 0x1C;
    } while (i != 6);
    return 1;
}
";
        let out = run(src, "func_80223E48");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("for (i = 0; i < 6; i++, p += 0x1C)"), "{}", out[0]);
    }

    #[test]
    fn rewrites_for_loop_guard_wrapping_existing_switch() {
        let src = "\
s32 f(void) {
    s32 i;
    for (i = 0; i < 6; i++) {
        if (arr[i].active) {
            switch (arr[i].type) {
                case 1:
                    foo(i);
                    break;
                default:
                    return 0;
            }
        }
    }
    return 1;
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("if (!(arr[i].active))"), "{}", out[0]);
        assert!(out[0].contains("continue;"), "{}", out[0]);
        assert!(out[0].contains("switch (arr[i].type)"), "{}", out[0]);
    }

    #[test]
    fn skips_non_constant_if_inside_guard() {
        let src = "\
s32 f(s32 x) {
    s32 i;
    for (i = 0; i < 6; i++) {
        if (arr[i].active) {
            if (arr[i].type == x) {
                foo(i);
            } else {
                return 0;
            }
        }
    }
    return 1;
}
";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn dispatch_answers() {
        let src = "s32 f(void) { s32 i; for (i = 0; i < 6; i++) { if (a[i]) { if (b[i] == 1) { g(); } else { return 0; } } } return 1; }";
        let a = [src, "f"];
        assert!(dispatch("loop_guard_continue_switch.variants", &a).is_some());
        assert!(dispatch("other", &a).is_none());
    }
}
