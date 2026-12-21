//! Hoist a loop-invariant assignment to a declared local (`a = arg0 & 0x7FFFFFFF;`)
//! out of a `while`/`for`/`do` loop, either into the local's declaration initializer
//! (`u32 a = arg0 & 0x7FFFFFFF;`) or immediately before the loop.
//!
//! Hypothesis (observed on `ido-5.3 -O2 -mips2` without compiler source):
//! - When a loop-invariant parameter expression such as `u32 a = arg0 & 0x7FFFFFFF;`
//!   was written before the loop in original C, IDO 5.3's `uopt` still sinks the
//!   `and $v0, $a0, $t3` instruction into the conditional block inside the loop
//!   where `a` is used, so m2c emits `a = arg0 & 0x7FFFFFFF;` inside that block.
//! - Recompiling with the assignment inside the loop causes IDO 5.3 to copy `arg0`
//!   out of `$a0` (`move $a3, $a0`) and place another loop local in `$a2`. Hoisting
//!   the assignment back out before the loop keeps `arg0` in `$a0` and restores the
//!   exact target register allocation (`aero-fighters-assaul/func_80208650`: 120 -> 0).

use super::integer_repair_support::{edit, view, IDENT};
use super::loop_invariant_key_copy::{loop_end, write_pattern};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "loop_invariant_local_assign_hoist";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 119,
    lanes: &["draft", "beam", "local"],
    archs: &["any"],
    directives: true,
    sdk: false,
};

struct LocalDecl {
    semi_pos: usize,
    uninitialized: bool,
}

fn is_type_or_kw(word: &str) -> bool {
    matches!(
        word,
        "void"
            | "char"
            | "short"
            | "int"
            | "long"
            | "float"
            | "double"
            | "signed"
            | "unsigned"
            | "s8"
            | "u8"
            | "s16"
            | "u16"
            | "s32"
            | "u32"
            | "s64"
            | "u64"
            | "f32"
            | "f64"
            | "const"
            | "volatile"
            | "register"
            | "static"
            | "extern"
            | "struct"
            | "union"
            | "enum"
            | "sizeof"
            | "return"
            | "goto"
            | "if"
            | "else"
            | "for"
            | "while"
            | "do"
            | "switch"
            | "case"
            | "default"
            | "break"
            | "continue"
            | "NULL"
    )
}

fn is_numeric_token(tok: &str) -> bool {
    tok.chars().next().is_some_and(|c| c.is_ascii_digit())
}

fn rfind_char(chars: &[char], target: char, end: usize) -> Option<usize> {
    chars[..end.min(chars.len())]
        .iter()
        .rposition(|&c| c == target)
}

fn parse_params(clean: &[char], opening: usize) -> Option<BTreeSet<String>> {
    let close_paren = rfind_char(clean, ')', opening)?;
    let open_paren = rfind_char(clean, '(', close_paren)?;
    let mut params = BTreeSet::new();
    let ident_re = re(IDENT);
    let inside = &clean[open_paren + 1..close_paren];
    for piece in inside.split(|&c| c == ',') {
        let hits = ident_re.find_all(piece);
        if let Some(last) = hits.last() {
            let name: String = group(piece, last, 0).iter().collect();
            if name != "void" && !is_type_or_kw(&name) {
                params.insert(name);
            }
        }
    }
    Some(params)
}

fn parse_leading_locals(clean: &[char], opening: usize) -> BTreeMap<String, LocalDecl> {
    let mut locals = BTreeMap::new();
    let mut pos = opening + 1;
    let decl_re = re(&format!(
        r"\s*(?:(?:const|register)\s+)?(?:struct\s+\w+|union\s+\w+|unsigned\s+\w+|signed\s+\w+|{IDENT})[\s*]+({IDENT})\s*(?:=\s*[^;]+)?;"
    ));
    loop {
        let Some(hit) = decl_re.match_at(clean, pos) else {
            break;
        };
        let (h0, h1) = span(&hit, 0);
        let ident: String = group(clean, &hit, 1).iter().collect();
        let slice_str: String = clean[h0..h1].iter().collect();
        if is_type_or_kw(&ident)
            || slice_str.contains("volatile")
            || slice_str.contains("return")
            || slice_str.contains("goto")
        {
            break;
        }
        let uninitialized = !slice_str.contains('=');
        let semi_pos = h1 - 1;
        locals.insert(
            ident,
            LocalDecl {
                semi_pos,
                uninitialized,
            },
        );
        pos = h1;
    }
    locals
}

fn line_start_of(chars: &[char], idx: usize) -> usize {
    let mut p = idx;
    while p > 0 && chars[p - 1] != '\n' {
        p -= 1;
    }
    p
}

fn line_end_with_newline(chars: &[char], idx: usize) -> usize {
    let mut p = idx;
    while p < chars.len() && chars[p] != '\n' {
        p += 1;
    }
    if p < chars.len() && chars[p] == '\n' {
        p += 1;
    }
    p
}

fn indent_of_line(chars: &[char], line_start: usize) -> String {
    let mut p = line_start;
    while p < chars.len() && (chars[p] == ' ' || chars[p] == '\t') {
        p += 1;
    }
    chars[line_start..p].iter().collect()
}

fn has_word(text: &[char], name: &str) -> bool {
    re(&format!(r"\b{name}\b")).search(text, 0).is_some()
}

fn is_address_taken(text: &[char], name: &str) -> bool {
    re(&format!(r"(?:^|[^&])&\s*\(*\s*{name}\b"))
        .search(text, 0)
        .is_some()
}

fn write_count(text: &[char], name: &str) -> usize {
    re(&write_pattern(name)).find_all(text).len()
}

fn rhs_is_pure_invariant(
    rhs: &str,
    lhs: &str,
    params: &BTreeSet<String>,
    locals: &BTreeMap<String, LocalDecl>,
    loop_slice: &[char],
    body_slice: &[char],
) -> Option<bool> {
    let trimmed = rhs.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Require at least one pure arithmetic/bitwise operator so we don't hoist bare copies or literals.
    let has_op = trimmed.contains('&')
        || trimmed.contains('|')
        || trimmed.contains('^')
        || trimmed.contains("<<")
        || trimmed.contains(">>")
        || trimmed.contains('+')
        || trimmed.contains('-')
        || trimmed.contains('*')
        || trimmed.contains('/')
        || trimmed.contains('%');
    if !has_op {
        return None;
    }
    // Reject memory dereferences, calls, side effects, ternary, commas, nested statements.
    if trimmed.contains("->")
        || trimmed.contains('[')
        || trimmed.contains(']')
        || trimmed.contains("++")
        || trimmed.contains("--")
        || trimmed.contains('=')
        || trimmed.contains('?')
        || trimmed.contains(',')
        || trimmed.contains(';')
        || trimmed.contains("M2C_FIELD")
    {
        return None;
    }
    // Reject unary pointer dereference `*(...)` or `*ident` (still allow binary multiply `a * b`).
    let rhs_chars = cs(trimmed);
    if re(r"(?:^|[(\s!~+-])\*").search(&rhs_chars, 0).is_some() {
        return None;
    }
    // Reject function calls `ident(`.
    for m in re(&format!(r"\b({IDENT})\s*\(")).find_all(&rhs_chars) {
        let callee: String = group(&rhs_chars, &m, 1).iter().collect();
        if !is_type_or_kw(&callee) {
            return None;
        }
    }

    let mut params_only = true;
    let mut saw_var = false;
    for m in re(&format!(r"\b{IDENT}\b")).find_all(&rhs_chars) {
        let tok: String = group(&rhs_chars, &m, 0).iter().collect();
        if is_type_or_kw(&tok) || is_numeric_token(&tok) {
            continue;
        }
        if tok == lhs {
            return None;
        }
        if params.contains(&tok) {
            saw_var = true;
        } else if locals.contains_key(&tok) {
            saw_var = true;
            params_only = false;
        } else {
            // Unknown identifier (e.g. global) — could alias or change across iterations.
            return None;
        }
        if write_count(loop_slice, &tok) > 0 || is_address_taken(body_slice, &tok) {
            return None;
        }
    }
    if !saw_var {
        return None;
    }
    Some(params_only)
}

fn push_unique(out: &mut Vec<(&'static str, Vec<char>)>, cand: Vec<char>, orig: &[char]) {
    if cand != orig && !out.iter().any(|(_, existing)| existing == &cand) {
        out.push((FAMILY, cand));
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(&'static str, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(params) = parse_params(clean, part.opening) else {
        return vec![];
    };
    let locals = parse_leading_locals(clean, part.opening);
    if locals.is_empty() {
        return vec![];
    }

    let body_slice = &clean[part.opening + 1..part.end];
    let loop_re = re(r"\b(?:for|while)\s*\(|\bdo\b(?=\s*[{\w])");
    let assign_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*([^;\n]+);[ \t]*$"));
    let mut out = vec![];

    for lp in finditer(&loop_re, clean, part.opening + 1, part.end) {
        if out.len() >= LIMIT {
            break;
        }
        let ls = lp[0].unwrap();
        let Some(le) = loop_end(clean, ls, part.end) else {
            continue;
        };
        if le <= ls || le > part.end {
            continue;
        }
        // Only hoist to before loops that start a statement at line level.
        let loop_line_start = line_start_of(clean, ls);
        if !clean[loop_line_start..ls].iter().all(|&c| py_isspace(c)) {
            continue;
        }
        let loop_slice = &clean[ls..le];
        let loop_indent = indent_of_line(clean, loop_line_start);

        for hit in finditer(&assign_re, clean, ls, le) {
            if out.len() >= LIMIT {
                break;
            }
            let (s0, s1) = span(&hit, 0);
            let lhs: String = group(clean, &hit, 1).iter().collect();
            let rhs: String = group(clean, &hit, 2).iter().collect();
            let Some(decl) = locals.get(&lhs) else {
                continue;
            };
            if params.contains(&lhs) {
                continue;
            }
            if write_count(body_slice, &lhs) != 1 || is_address_taken(body_slice, &lhs) {
                continue;
            }
            // Must not be referenced before the loop (after its declaration).
            if has_word(&clean[decl.semi_pos + 1..ls], &lhs) {
                continue;
            }
            // Must actually be used after the assignment inside the loop.
            if !has_word(&clean[s1..le], &lhs) {
                continue;
            }
            let Some(params_only) =
                rhs_is_pure_invariant(&rhs, &lhs, &params, &locals, loop_slice, body_slice)
            else {
                continue;
            };

            let stmt_del_start = line_start_of(source, s0);
            let stmt_del_end = line_end_with_newline(source, s1);
            let rhs_trimmed = rhs.trim();

            // Variant 1: fold into uninitialized declaration initializer when rhs uses only params.
            if decl.uninitialized && params_only && decl.semi_pos < stmt_del_start {
                let edits: Vec<Edit> = vec![
                    (
                        decl.semi_pos,
                        decl.semi_pos,
                        cs(&format!(" = {rhs_trimmed}")),
                    ),
                    (stmt_del_start, stmt_del_end, vec![]),
                ];
                push_unique(&mut out, edit(source, &edits), source);
            }

            // Variant 2: insert assignment immediately before the loop.
            if out.len() < LIMIT && loop_line_start < stmt_del_start {
                let insert_text = format!("{loop_indent}{lhs} = {rhs_trimmed};\n");
                let edits: Vec<Edit> = vec![
                    (loop_line_start, loop_line_start, cs(&insert_text)),
                    (stmt_del_start, stmt_del_end, vec![]),
                ];
                push_unique(&mut out, edit(source, &edits), source);
            }
        }
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_invariant_local_assign_hoist.variants" => {
            let out = variants(&text(args[0]), &text(args[1]));
            Some(list(&out, |(family, source)| {
                tuple(&[s(&cs(family)), s(source)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hoists_loop_invariant_param_mask_into_decl_and_preloop() {
        let before = "\
typedef struct {
    s32 w0;
    u32 w1;
} GfxW;

s32 func_80208650(s32 arg0, GfxW *arg1) {
    s32 cmd;
    s32 w0;
    u32 w1;
    u32 a;

    while ((cmd = (u32)(arg1->w0 & 0xFF000000) >> 24) != 0xB8) {
        w0 = arg1->w0;
        w1 = arg1->w1;
        arg1++;
        if (cmd == 4) {
            a = arg0 & 0x7FFFFFFF;
            if (a >= w1 && a < (w0 & 0xFFFF) + w1) {
                return 1;
            }
        }
    }
    return 0;
}
";
        let out = variants(&cs(before), &cs("func_80208650"));
        let rendered: Vec<String> = out.iter().map(|(_, s)| s.iter().collect()).collect();
        let expected_decl = "\
typedef struct {
    s32 w0;
    u32 w1;
} GfxW;

s32 func_80208650(s32 arg0, GfxW *arg1) {
    s32 cmd;
    s32 w0;
    u32 w1;
    u32 a = arg0 & 0x7FFFFFFF;

    while ((cmd = (u32)(arg1->w0 & 0xFF000000) >> 24) != 0xB8) {
        w0 = arg1->w0;
        w1 = arg1->w1;
        arg1++;
        if (cmd == 4) {
            if (a >= w1 && a < (w0 & 0xFFFF) + w1) {
                return 1;
            }
        }
    }
    return 0;
}
";
        let expected_preloop = "\
typedef struct {
    s32 w0;
    u32 w1;
} GfxW;

s32 func_80208650(s32 arg0, GfxW *arg1) {
    s32 cmd;
    s32 w0;
    u32 w1;
    u32 a;

    a = arg0 & 0x7FFFFFFF;
    while ((cmd = (u32)(arg1->w0 & 0xFF000000) >> 24) != 0xB8) {
        w0 = arg1->w0;
        w1 = arg1->w1;
        arg1++;
        if (cmd == 4) {
            if (a >= w1 && a < (w0 & 0xFFFF) + w1) {
                return 1;
            }
        }
    }
    return 0;
}
";
        assert!(
            rendered.contains(&expected_decl.to_string()),
            "expected declaration-initializer hoist in {rendered:#?}"
        );
        assert!(
            rendered.contains(&expected_preloop.to_string()),
            "expected pre-loop hoist in {rendered:#?}"
        );
    }

    #[test]
    fn skips_loop_variant_rhs_and_reassigned_local() {
        let src = "\
s32 f(s32 arg0, u32 *arg1) {
    u32 w0;
    u32 len;
    u32 x;
    x = 0;
    while (*arg1 != 0) {
        w0 = *arg1++;
        len = w0 & 0xFFFF;
        x = arg0 & 0xFF;
        if (len == x) {
            return 1;
        }
    }
    return 0;
}
";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
