//! Pair changing unused-result callee prototypes from integer to `void` with
//! comma-wrapping `(0, <inner_deref>)` on a following nested pointer-dereference
//! store base (and offer a `do { ... } while (0);` fallback when prototypes are
//! not candidate-owned).
//!
//! Hypothesis (observed on `ido-7.1 -O2 -mips2` without compiler source):
//! After a call whose prototype is `s32 callee(...)`, IDO treats `$v0` as
//! defined/clobbered by the call result and allocates a following inline nested
//! dereference `*(T *)((char *)*(void **)((char *)arg0 + off1) + off2) = val;`
//! into the next `$tN` temp register (e.g. `$t3`) instead of `$v0`. Wrapping
//! the inner dereference in `(0, ...)` alone moves it to `$v1` (still avoiding
//! `$v0`). Changing the unused-result callee prototype to `void` together with
//! `(0, ...)` — or wrapping the comma-deref store in `do { ... } while (0);` —
//! lets IDO allocate `$v0` directly. Closed `func_80301374` (10 -> 0).

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_void_call_comma_deref_base";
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

fn find_matching_paren(chars: &[char], open: usize) -> Option<usize> {
    if open >= chars.len() || chars[open] != '(' {
        return None;
    }
    let mut depth = 0usize;
    for (idx, &ch) in chars.iter().enumerate().skip(open) {
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(idx);
            }
        }
    }
    None
}

/// Unwrap grouping parens starting at `start` and parse `*(...)` or `*(Type *)(...)`.
/// Returns `None` if already wrapped in `(0, ...)` or not a pointer dereference.
fn parse_inner_deref_at(lhs: &[char], start: usize) -> Option<(usize, usize)> {
    let mut p = start;
    while p < lhs.len() && lhs[p].is_whitespace() {
        p += 1;
    }
    // Unwrap one or more grouping parens around the inner deref,
    // skipping if it is already a `(0, ...)` comma expression.
    while p < lhs.len() && lhs[p] == '(' {
        let mut q = p + 1;
        while q < lhs.len() && lhs[q].is_whitespace() {
            q += 1;
        }
        if q + 1 < lhs.len() && lhs[q] == '0' {
            let mut r = q + 1;
            while r < lhs.len() && lhs[r].is_whitespace() {
                r += 1;
            }
            if r < lhs.len() && lhs[r] == ',' {
                return None;
            }
        }
        if q < lhs.len() && lhs[q] == '*' {
            p = q;
            break;
        }
        // Check if the parens wrap a `*...` expression after another paren.
        if q < lhs.len() && lhs[q] == '(' {
            p = q;
            continue;
        }
        break;
    }

    if p >= lhs.len() || lhs[p] != '*' {
        return None;
    }
    // Parse `*(...)` or `*(Type *)(...)` starting at `p`.
    let mut cur = p + 1;
    while cur < lhs.len() && lhs[cur].is_whitespace() {
        cur += 1;
    }
    if cur >= lhs.len() || lhs[cur] != '(' {
        return None;
    }
    let close1 = find_matching_paren(lhs, cur)?;
    let mut end = close1 + 1;
    // If `lhs[cur..=close1]` is a cast like `(void **)`, consume the operand after it.
    let inner_txt: String = lhs[cur..=close1].iter().collect();
    if inner_txt.contains('*') {
        let mut next = end;
        while next < lhs.len() && lhs[next].is_whitespace() {
            next += 1;
        }
        if next < lhs.len() && lhs[next] == '(' {
            if let Some(close2) = find_matching_paren(lhs, next) {
                end = close2 + 1;
            }
        }
    }
    Some((p, end))
}

/// Locate an inner pointer dereference on the LHS of a store statement, either
/// immediately following a byte-pointer cast `(char *)` / `(s8 *)` / `(u8 *)`
/// or directly inside the outer pointer cast `*(T *)(*(U **)(...) + off) = val;`.
/// Returns `(start, end)` relative to `stmt` covering the inner `*...` expression.
fn find_inner_deref_span(stmt: &[char]) -> Option<(usize, usize)> {
    // Only consider LHS before top-level `=`.
    let mut depth = 0usize;
    let mut eq_pos = None;
    for (i, &c) in stmt.iter().enumerate() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '=' if depth == 0 => {
                if i + 1 < stmt.len() && stmt[i + 1] == '=' {
                    continue;
                }
                if i > 0 && matches!(stmt[i - 1], '!' | '<' | '>' | '=') {
                    continue;
                }
                eq_pos = Some(i);
                break;
            }
            _ => {}
        }
    }
    let lhs = &stmt[..eq_pos?];
    let first_non_ws = lhs.iter().position(|c| !c.is_whitespace())?;
    if lhs[first_non_ws] != '*' {
        return None;
    }

    // Form 1: explicit byte-pointer cast `(char *)` / `(s8 *)` / `(u8 *)` before the inner deref.
    let cast_rx = re(r"\(\s*(?:char|s8|u8)\s*\*\s*\)");
    for m in finditer(&cast_rx, lhs, 0, lhs.len()) {
        let (_, cast_end) = span(&m, 0);
        if let Some(res) = parse_inner_deref_at(lhs, cast_end) {
            return Some(res);
        }
    }

    // Form 2: direct typed inner deref inside the outer pointer cast, e.g.
    // `*(f32 *)(*(u8 **)(arg0 + 0x14) + 0x7160) = 9.0f;`.
    let mut p = first_non_ws + 1;
    while p < lhs.len() && lhs[p].is_whitespace() {
        p += 1;
    }
    // Optional grouping paren around `(T *)(...)` as in `*((f32 *)(...))`.
    while p < lhs.len() && lhs[p] == '(' {
        let close = find_matching_paren(lhs, p)?;
        let inner: String = lhs[p + 1..close].iter().collect();
        if inner.contains('*') && !inner.contains('(') {
            // This paren is the outer type cast `(T *)`.
            p = close + 1;
            break;
        }
        p += 1;
        while p < lhs.len() && lhs[p].is_whitespace() {
            p += 1;
        }
    }
    while p < lhs.len() && lhs[p].is_whitespace() {
        p += 1;
    }
    if p < lhs.len() && lhs[p] == '(' {
        return parse_inner_deref_at(lhs, p + 1);
    }
    None
}

/// Check whether `callee`'s return value is ever used in `body` (as opposed to
/// only being called as a standalone statement `callee(...);`).
fn callee_result_unused(body: &[char], callee: &str) -> bool {
    let call_rx = re(&format!(r"\b{callee}\s*\("));
    let matches = finditer(&call_rx, body, 0, body.len());
    if matches.is_empty() {
        return false;
    }
    for m in matches {
        let (start, _) = span(&m, 0);
        // Walk backwards on the same line: must only see whitespace before `callee(`.
        let mut i = start;
        while i > 0 && body[i - 1] != '\n' {
            i -= 1;
            if !body[i].is_whitespace() {
                return false;
            }
        }
    }
    true
}

/// Find a candidate-owned prototype `<ret_ty> <callee>(...);` before the function body.
/// Returns `(ret_start, ret_end)` covering `<ret_ty>` in `source`.
fn find_int_proto_ret_span(prefix: &[char], callee: &str) -> Option<(usize, usize)> {
    let proto_rx = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?(s32|u32|int)\s+{callee}\s*\([^;\n]*\)[ \t]*;"
    ));
    let m = proto_rx.search(prefix, 0)?;
    Some(span(&m, 1))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let fn_name: String = name.iter().collect();
    let body_start = part.opening + 1;
    let body_end = part.end - 1;
    let body = &part.clean[body_start..body_end];
    let prefix = &part.clean[..part.opening];

    // Find standalone call statement immediately followed by a store statement.
    let pair_rx = re_m(&format!(
        r"^([ \t]*)({IDENT})\([^;\n]*\);[ \t]*\n([ \t]*)(\*[^\n;]+=[ \t]*[^\n;]+;)"
    ));

    // Pre-collect all candidate-owned integer prototypes whose result is unused in `body`.
    let all_proto_rx = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?(s32|u32|int)\s+({IDENT})\s*\([^;\n]*\)[ \t]*;"
    ));
    let mut all_unused_protos: Vec<(String, usize, usize)> = Vec::new();
    for pm in finditer(&all_proto_rx, prefix, 0, prefix.len()) {
        let cname: String = group(prefix, &pm, 2).iter().collect();
        if cname != fn_name && callee_result_unused(body, &cname) {
            let (rs, re_) = span(&pm, 1);
            all_unused_protos.push((cname, rs, re_));
        }
    }

    let mut out = Vec::new();
    let mut seen: Vec<Vec<char>> = Vec::new();
    let mut push = |cand: Vec<char>| -> bool {
        if cand != source && !seen.contains(&cand) && out.len() < LIMIT {
            seen.push(cand.clone());
            out.push((cs(FAMILY), cand));
        }
        out.len() >= LIMIT
    };

    for m in finditer(&pair_rx, body, 0, body.len()) {
        let callee: String = group(body, &m, 2).iter().collect();
        let (stmt_s, stmt_e) = span(&m, 4);
        let stmt = &body[stmt_s..stmt_e];
        let Some((inner_s, inner_e)) = find_inner_deref_span(stmt) else {
            continue;
        };

        let abs_inner_s = body_start + stmt_s + inner_s;
        let abs_inner_e = body_start + stmt_s + inner_e;
        let inner_txt: String = source[abs_inner_s..abs_inner_e].iter().collect();
        let comma_inner = cs(&format!("(0, {inner_txt})"));

        // 1. Preceding callee `s32/u32/int -> void` + `(0, inner_deref)`.
        if callee_result_unused(body, &callee) {
            if let Some((rs, re_)) = find_int_proto_ret_span(prefix, &callee) {
                if push(edit(
                    source,
                    &[(rs, re_, cs("void")), (abs_inner_s, abs_inner_e, comma_inner.clone())],
                )) {
                    break;
                }
            }
        }

        // 2. All unused-result integer callees `-> void` + `(0, inner_deref)`.
        if all_unused_protos.len() > 1 {
            let mut edits: Vec<(usize, usize, Vec<char>)> = all_unused_protos
                .iter()
                .map(|(_, rs, re_)| (*rs, *re_, cs("void")))
                .collect();
            edits.push((abs_inner_s, abs_inner_e, comma_inner.clone()));
            if push(edit(source, &edits)) {
                break;
            }
        }

        // 2b. Plain `(0, inner_deref)` when the preceding callee is already `void`
        //     (or has no candidate-owned integer prototype).
        if find_int_proto_ret_span(prefix, &callee).is_none() {
            if push(edit(source, &[(abs_inner_s, abs_inner_e, comma_inner.clone())])) {
                break;
            }
        }

        // 3. `do { <comma-deref store> } while (0);` fallback (works even when
        //    the callee prototype is in the shared header).
        let abs_stmt_s = body_start + stmt_s;
        let abs_stmt_e = body_start + stmt_e;
        let before_inner: String = source[abs_stmt_s..abs_inner_s].iter().collect();
        let after_inner: String = source[abs_inner_e..abs_stmt_e].iter().collect();
        let wrapped_stmt = cs(&format!(
            "do {{ {before_inner}(0, {inner_txt}){after_inner} }} while (0);"
        ));
        if push(edit(source, &[(abs_stmt_s, abs_stmt_e, wrapped_stmt)])) {
            break;
        }
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_void_call_comma_deref_base.variants" => {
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

    #[test]
    fn rewrites_void_proto_and_comma_wraps_inner_deref() {
        let before = "\
s32 func_802AEDD4();
s32 func_8030888C(void *, s32, s32, s32, s32, s32, f32, s32);
s32 func_80309B08();
s32 func_80301374(void *arg0, void *arg1, f32 arg2)
{
  *((s32 *) (((char *) arg0) + 0x4170)) = func_802AEDD4(arg1, 1);
  func_8030888C(arg0, 0, 0, 0, 0xFF, 0, -7.0f, 0);
  *((f32 *) (((char *) (*((void **) (((char *) arg0) + 0x14)))) + 0x7160)) = 8.0f;
  func_80309B08(0, 0, 0);
  return 1;
}
";
        let out = variants(&cs(before), &cs("func_80301374"));
        let texts: Vec<String> = out.iter().map(|(_, c)| c.iter().collect()).collect();

        // Variant 1: preceding callee -> void + (0, inner_deref), used callee kept s32.
        assert!(texts.iter().any(|t| {
            t.contains("s32 func_802AEDD4();")
                && t.contains("void func_8030888C(")
                && t.contains(
                    "*((f32 *) (((char *) ((0, *((void **) (((char *) arg0) + 0x14))))) + 0x7160)) = 8.0f;",
                )
        }));

        // Variant 2: all unused-result callees -> void + (0, inner_deref).
        assert!(texts.iter().any(|t| {
            t.contains("s32 func_802AEDD4();")
                && t.contains("void func_8030888C(")
                && t.contains("void func_80309B08();")
                && t.contains("(0, *((void **) (((char *) arg0) + 0x14)))")
        }));

        // Variant 3: do { ... } while (0) fallback with (0, inner_deref).
        assert!(texts.iter().any(|t| {
            t.contains(
                "do { *((f32 *) (((char *) ((0, *((void **) (((char *) arg0) + 0x14))))) + 0x7160)) = 8.0f; } while (0);",
            )
        }));
    }

    #[test]
    fn skips_already_comma_wrapped_inner_deref() {
        let already = "\
void func_8030888C(void *);
void f(void *arg0) {
  func_8030888C(arg0);
  *((f32 *) (((char *) ((0, *((void **) (((char *) arg0) + 0x14))))) + 0x7160)) = 8.0f;
}
";
        assert!(variants(&cs(already), &cs("f")).is_empty());
    }

    #[test]
    fn wraps_direct_typed_inner_deref_after_void_call() {
        let before = "\
void func_8030888C(void *, s32, s32, s32, s32, s32, f32, s32);
s32 func_802A0B50(u8 *arg0) {
    func_8030888C(arg0, 0, 0, 0, 0xFF, 0, -7.0f, 0);
    *(f32 *)(*(u8 **)(arg0 + 0x14) + 0x7160) = 9.0f;
    return 1;
}
";
        let out = variants(&cs(before), &cs("func_802A0B50"));
        let texts: Vec<String> = out.iter().map(|(_, c)| c.iter().collect()).collect();
        assert!(texts.iter().any(|t| {
            t.contains("*(f32 *)((0, *(u8 **)(arg0 + 0x14)) + 0x7160) = 9.0f;")
                && !t.contains("do {")
        }));
        assert!(texts.iter().any(|t| {
            t.contains("do { *(f32 *)((0, *(u8 **)(arg0 + 0x14)) + 0x7160) = 9.0f; } while (0);")
        }));

        // Already comma-wrapped direct form is skipped.
        let already = before.replace(
            "*(f32 *)(*(u8 **)(arg0 + 0x14) + 0x7160) = 9.0f;",
            "*(f32 *)((0, *(u8 **)(arg0 + 0x14)) + 0x7160) = 9.0f;",
        );
        assert!(variants(&cs(&already), &cs("func_802A0B50")).is_empty());

        // Plain single-level store is skipped.
        let plain = before.replace(
            "*(f32 *)(*(u8 **)(arg0 + 0x14) + 0x7160) = 9.0f;",
            "*(f32 *)(arg0 + 0x18) = 9.0f;",
        );
        assert!(variants(&cs(&plain), &cs("func_802A0B50")).is_empty());
    }
}
