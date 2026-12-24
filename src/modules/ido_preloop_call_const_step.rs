//! Keep a pre-loop constant in a callee-saved register under IDO 7.1 `-O2` by
//! stepping it from a constant argument of a pre-loop call (`y = K1; f(..., y);
//! ...; y -= (K1 - K2);`).
//!
//! Hypothesis (observed on `ido-7.1 -O2 -mips2` without compiler source):
//! Writing `y = K2;` (or passing `K2` directly as a literal) into a call inside
//! a loop lets `uopt` constant-propagate `K2` into an in-loop `addiu $aN, $zero, K2`
//! instead of keeping `addiu $sN, $zero, K2` before the loop with `move $aN, $sN`
//! inside it. When `y` is instead initialized to a pre-loop call's constant `K1`,
//! passed to that call, and stepped by `y -= (K1 - K2)` (or `y += (K2 - K1)`)
//! before the loop, `uopt` folds the step across the call into `addiu $sN, $zero, K2`
//! before the loop and does not constant-propagate `y` into the loop.
//!
//! Case: `func_802CA7AC` in `aero-fighters-assaul` (`ido-7.1 -O2 -mips2`, 78 insns):
//! `drawTextAt(0x3C, 0x7E, D_80327264); var_s3 = 0x7B; y = 0x48; for (...)` scored
//! 524 (`addiu $a3, $zero, 0x48` inside the loop, missing `$s7` save/restore and
//! shifting `$s0..$s6` stack offsets by 4); rewriting to
//! `y = 0x7E; drawTextAt(0x3C, y, D_80327264); var_s3 = 0x7B; y -= 0x36;` scored 0.

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_preloop_call_const_step";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 116,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

fn parse_int_lit(s: &str) -> Option<(i64, bool)> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok().map(|v| (v, true))
    } else {
        t.parse::<i64>().ok().map(|v| (v, false))
    }
}

fn format_step(delta: i64, use_hex: bool) -> String {
    if use_hex {
        format!("0x{:X}", delta)
    } else {
        format!("{}", delta)
    }
}

/// Find the closing `)` matching the `(` at `open`.
fn match_paren(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Find the closing `}` matching the `{` at `open`.
fn match_brace(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Split top-level comma-separated argument spans inside `t[args_start..args_end]`.
fn split_args(t: &[char], args_start: usize, args_end: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut depth = 0i64;
    let mut start = args_start;
    for (i, &c) in t.iter().enumerate().take(args_end).skip(args_start) {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < args_end {
        out.push((start, args_end));
    }
    out
}

/// Trim whitespace from a span in `t`.
fn trim_span(t: &[char], mut a: usize, mut b: usize) -> (usize, usize) {
    while a < b && t[a].is_whitespace() {
        a += 1;
    }
    while b > a && t[b - 1].is_whitespace() {
        b -= 1;
    }
    (a, b)
}

/// Leading whitespace of the line containing `pos` in `t`.
fn line_indent(t: &[char], pos: usize) -> (usize, String) {
    let line_start = t[..pos]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |i| i + 1);
    let indent: String = t[line_start..]
        .iter()
        .take_while(|&&c| c == ' ' || c == '\t')
        .collect();
    (line_start, indent)
}

struct CallArgLit {
    stmt_line_start: usize,
    indent: String,
    arg_start: usize,
    arg_end: usize,
    val: i64,
    is_hex: bool,
    raw: String,
}

/// Find small positive integer literal arguments (2..=0x7FFF) in the last call
/// statement before `limit_abs` in `clean`.
fn last_preloop_call_lits(clean: &[char], search_start: usize, limit_abs: usize) -> Vec<CallArgLit> {
    let slice = &clean[search_start..limit_abs];
    let call_pat = re(&format!(r"(?m)^([ \t]*){IDENT}\s*\("));
    let matches = finditer(&call_pat, slice, 0, slice.len());
    for m in matches.into_iter().rev() {
        let (ms, me) = span(&m, 0);
        let open_abs = search_start + me - 1;
        let Some(close_abs) = match_paren(clean, open_abs) else {
            continue;
        };
        if close_abs >= limit_abs {
            continue;
        }
        // Verify statement ends with `;` right after `)`
        let after = clean[close_abs + 1..limit_abs]
            .iter()
            .find(|c| !c.is_whitespace())
            .copied();
        if after != Some(';') {
            continue;
        }
        let stmt_abs = search_start + ms;
        let (stmt_line_start, indent) = line_indent(clean, stmt_abs);
        let mut lits = Vec::new();
        for (a, b) in split_args(clean, open_abs + 1, close_abs) {
            let (ta, tb) = trim_span(clean, a, b);
            let raw: String = clean[ta..tb].iter().collect();
            if let Some((val, is_hex)) = parse_int_lit(&raw) {
                if (2..=0x7FFF).contains(&val) {
                    lits.push(CallArgLit {
                        stmt_line_start,
                        indent: indent.clone(),
                        arg_start: ta,
                        arg_end: tb,
                        val,
                        is_hex,
                        raw,
                    });
                }
            }
        }
        if !lits.is_empty() {
            return lits;
        }
    }
    Vec::new()
}

/// Find the position just after the last top-level declaration at the start of `body`.
fn after_declarations(clean: &[char], body_start: usize, body_end: usize) -> usize {
    let decl_pat = re(r"(?m)^[ \t]*(?:(?:register|const|volatile|unsigned|signed|struct|union|enum)\s+)*[A-Za-z_]\w*(?:\s*\*+)?\s+[A-Za-z_]\w*(?:\s*\[[^\]]*\])?\s*;[ \t]*\n?");
    let body = &clean[body_start..body_end];
    let mut pos = 0;
    while pos < body.len() {
        let rest_ws = body[pos..].iter().take_while(|c| c.is_whitespace()).count();
        let next = pos + rest_ws;
        if next >= body.len() {
            break;
        }
        if let Some(m) = decl_pat.search(body, next) {
            if m[0] == Some(next) {
                pos = m[1].unwrap();
                continue;
            }
        }
        break;
    }
    body_start + pos
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body_start = part.opening + 1;
    let body_end = part.end - 1;
    let clean = &part.clean;
    let body = &clean[body_start..body_end];

    let loop_pat = re(r"(?m)^([ \t]*)(?:for|while|do)\b");
    let loops = finditer(&loop_pat, body, 0, body.len());
    if loops.is_empty() {
        return vec![];
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut push = |cand: Vec<char>| -> bool {
        if cand != source && !out.iter().any(|(_, c)| *c == cand) {
            out.push((cs(FAMILY), cand));
        }
        out.len() >= LIMIT
    };

    for lm in loops {
        let (ls, _) = span(&lm, 0);
        let loop_abs = body_start + ls;
        let (loop_line_start, loop_indent) = line_indent(clean, loop_abs);
        // A loop on the line of the function's `{`: no statement line comes before it to change, and its line starts before
        // the body does (a deep search panicked: "slice index starts at 63 but ends at 0").
        if loop_line_start < body_start {
            continue;
        }

        // Find the loop's `{ ... }` body.
        let Some(brace_rel) = clean[loop_abs..body_end].iter().position(|&c| c == '{') else {
            continue;
        };
        let loop_open = loop_abs + brace_rel;
        let Some(loop_close) = match_brace(clean, loop_open) else {
            continue;
        };

        let pre_lits = last_preloop_call_lits(clean, body_start, loop_line_start);
        if pre_lits.is_empty() {
            continue;
        }
        let call_end_abs = pre_lits[0].arg_end;
        let between = &clean[call_end_abs..loop_line_start];
        let loop_body = &clean[loop_open..loop_close];

        // Case A: an existing local `y = K2;` assigned between the pre-loop call and the loop,
        // read inside the loop, not modified inside the loop, not address-taken.
        let assign_pat = re(&format!(
            r"(?m)^([ \t]*)({IDENT})\s*=\s*(0[xX][0-9a-fA-F]+|[0-9]+)\s*;"
        ));
        for am in finditer(&assign_pat, between, 0, between.len()) {
            let (as_, ae) = span(&am, 0);
            let var: String = group(between, &am, 2).iter().collect();
            let k2_raw: String = group(between, &am, 3).iter().collect();
            let Some((k2, k2_hex)) = parse_int_lit(&k2_raw) else {
                continue;
            };
            if !(2..=0x7FFF).contains(&k2) {
                continue;
            }
            // Must be used inside the loop and not written or address-taken in the function
            // (other than this single assignment).
            let var_use = re(&format!(r"\b{var}\b"));
            if var_use.search(loop_body, 0).is_none() {
                continue;
            }
            let addr = re(&format!(r"(?&)\s*{var}\b"));
            if addr.search(body, 0).is_some() {
                continue;
            }
            let writes = re(&format!(r"\b{var}\s*(?:=(?!=)|[+\-*/%&|^]=|\+\+|--)"));
            if finditer(&writes, body, 0, body.len()).len() != 1 {
                continue;
            }

            let assign_abs_start = call_end_abs + as_;
            let assign_abs_end = call_end_abs + ae;
            let assign_indent: String = group(between, &am, 1).iter().collect();

            for pre in &pre_lits {
                if pre.val == k2 {
                    continue;
                }
                let use_hex = pre.is_hex || k2_hex;
                let step_stmt = if pre.val > k2 {
                    format!(
                        "{assign_indent}{var} -= {};",
                        format_step(pre.val - k2, use_hex)
                    )
                } else {
                    format!(
                        "{assign_indent}{var} += {};",
                        format_step(k2 - pre.val, use_hex)
                    )
                };
                let init_line = format!("{}{var} = {};\n", pre.indent, pre.raw);
                let cand = edit(
                    source,
                    &[
                        (pre.stmt_line_start, pre.stmt_line_start, cs(&init_line)),
                        (pre.arg_start, pre.arg_end, cs(&var)),
                        (assign_abs_start, assign_abs_end, cs(&step_stmt)),
                    ],
                );
                if push(cand) {
                    return out;
                }
            }
        }

        // Case B: an inline integer literal `K2` passed as an argument to a call inside the loop.
        let in_call_pat = re(&format!(r"\b{IDENT}\s*\("));
        let decl_insert = after_declarations(clean, body_start, body_end);
        let mut fresh_name = "__ido_step_y".to_string();
        let mut idx = 1usize;
        while re(&format!(r"\b{fresh_name}\b")).search(body, 0).is_some() {
            fresh_name = format!("__ido_step_y{idx}");
            idx += 1;
        }
        let decl_indent = if decl_insert > body_start {
            line_indent(clean, decl_insert.saturating_sub(1)).1
        } else {
            loop_indent.clone()
        };
        let decl_line = format!("{decl_indent}s32 {fresh_name};\n");

        for cm in finditer(&in_call_pat, loop_body, 0, loop_body.len()) {
            let (_, ce) = span(&cm, 0);
            let open_abs = loop_open + ce - 1;
            let Some(close_abs) = match_paren(clean, open_abs) else {
                continue;
            };
            if close_abs >= loop_close {
                continue;
            }
            for (a, b) in split_args(clean, open_abs + 1, close_abs) {
                let (ta, tb) = trim_span(clean, a, b);
                let raw: String = clean[ta..tb].iter().collect();
                let Some((k2, k2_hex)) = parse_int_lit(&raw) else {
                    continue;
                };
                if !(2..=0x7FFF).contains(&k2) {
                    continue;
                }
                for pre in &pre_lits {
                    if pre.val == k2 {
                        continue;
                    }
                    let use_hex = pre.is_hex || k2_hex;
                    let step_line = if pre.val > k2 {
                        format!(
                            "{loop_indent}{fresh_name} -= {};\n",
                            format_step(pre.val - k2, use_hex)
                        )
                    } else {
                        format!(
                            "{loop_indent}{fresh_name} += {};\n",
                            format_step(k2 - pre.val, use_hex)
                        )
                    };
                    let init_line = format!("{}{fresh_name} = {};\n", pre.indent, pre.raw);
                    let cand = edit(
                        source,
                        &[
                            (decl_insert, decl_insert, cs(&decl_line)),
                            (pre.stmt_line_start, pre.stmt_line_start, cs(&init_line)),
                            (pre.arg_start, pre.arg_end, cs(&fresh_name)),
                            (loop_line_start, loop_line_start, cs(&step_line)),
                            (ta, tb, cs(&fresh_name)),
                        ],
                    );
                    if push(cand) {
                        return out;
                    }
                }
            }
        }
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_preloop_call_const_step.variants" => {
            let out = variants(&text(args[0]), &text(args[1]));
            Some(list(&out, |(family, source)| {
                tuple(&[s(family), s(source)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(t: &[char]) -> String {
        t.iter().collect()
    }

    #[test]
    fn steps_existing_preloop_local_from_preloop_call_constant() {
        let before = "\
void func_802CA7AC(void *arg0) {
    s32 sp44;
    s32 var_s1;
    s32 var_s3;
    s32 y;

    drawTextAt(0x3C, 0x7E, D_80327264);
    var_s3 = 0x7B;
    y = 0x48;
    for (var_s1 = 0; var_s1 < 2; var_s1++) {
        if (sp44 != 0) continue;
        func_802CB730(arg0, D_80327250[sp44][var_s1], var_s3, y, sp44, var_s1);
    }
}
";
        let expected = "\
void func_802CA7AC(void *arg0) {
    s32 sp44;
    s32 var_s1;
    s32 var_s3;
    s32 y;

    y = 0x7E;
    drawTextAt(0x3C, y, D_80327264);
    var_s3 = 0x7B;
    y -= 0x36;
    for (var_s1 = 0; var_s1 < 2; var_s1++) {
        if (sp44 != 0) continue;
        func_802CB730(arg0, D_80327250[sp44][var_s1], var_s3, y, sp44, var_s1);
    }
}
";
        let out = variants(&cs(before), &cs("func_802CA7AC"));
        assert!(
            out.iter().any(|(f, c)| st(f) == FAMILY && st(c) == expected),
            "{:?}",
            out.iter().map(|(_, c)| st(c)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn steps_inline_loop_call_literal_via_fresh_local() {
        let before = "\
void func_802CA7AC(void *arg0) {
    s32 sp44;
    s32 var_s1;
    s32 var_s3;

    drawTextAt(0x3C, 0x7E, D_80327264);
    var_s3 = 0x7B;
    for (var_s1 = 0; var_s1 < 2; var_s1++) {
        if (sp44 != 0) continue;
        func_802CB730(arg0, D_80327250[sp44][var_s1], var_s3, 0x48, sp44, var_s1);
    }
}
";
        let out = variants(&cs(before), &cs("func_802CA7AC"));
        assert!(
            out.iter().any(|(f, c)| {
                let s = st(c);
                st(f) == FAMILY
                    && s.contains("s32 __ido_step_y;\n")
                    && s.contains("__ido_step_y = 0x7E;\n    drawTextAt(0x3C, __ido_step_y, D_80327264);")
                    && s.contains("__ido_step_y -= 0x36;\n    for (var_s1 = 0;")
                    && s.contains("func_802CB730(arg0, D_80327250[sp44][var_s1], var_s3, __ido_step_y, sp44, var_s1);")
            }),
            "{:?}",
            out.iter().map(|(_, c)| st(c)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn skips_when_local_is_modified_in_loop() {
        let before = "\
void f(void) {
    s32 i;
    s32 y;

    drawTextAt(0x3C, 0x7E, 0);
    y = 0x48;
    for (i = 0; i < 2; i++) {
        func_802CB730(y);
        y -= 0x12;
    }
}
";
        let out = variants(&cs(before), &cs("f"));
        assert!(out.is_empty(), "{:?}", out.iter().map(|(_, c)| st(c)).collect::<Vec<_>>());
    }

    #[test]
    fn a_loop_on_the_line_of_the_opening_brace_is_left_alone() {
        let one_line = "void f(s32 i) { while (i) {\n        h(200);\n        i--;\n    }\n}\n";
        assert!(variants(&cs(one_line), &cs("f")).is_empty());
        assert!(variants(&cs(&format!("s32 a;\n{one_line}")), &cs("f")).is_empty());
    }
}
