//! Rust-only repair: split a folded two-offset pointer store and volatile-reload a guarded reread.
//!
//! Hypothesis (observed on `ido-7.1 -O2 -mips2` without compiler source):
//! When m2c writes a cached base pointer followed by a two-constant-offset store and a guarded
//! reread of the same field:
//! ```c
//! temp_a0 = *(u8 **)(arg0 + 0x14);
//! *(f32 *)(temp_a0 + 0x6D0 + 0x170) = *(f32 *)(temp_a0 + 0x32AC) - arg1;
//! temp_a0 = *(u8 **)(arg0 + 0x14);
//! if (*(f32 *)(temp_a0 + 0x32AC) < 3600.0f) {
//!     func_802AFFF8(temp_a0, *(f32 *)(temp_a0 + 0x32AC) + 60.0f);
//! }
//! ```
//! IDO `-O2` folds `0x6D0 + 0x170` into a single `0x840($a0)` store offset and CSEs the two
//! `0x32AC($a0)` loads across the `if` branch. Moving the sequence into a compound block with a
//! sub-pointer local (`u8 *__subptr = <base> + 0x6D0;`) and a scalar local
//! (`f32 __val = *(f32 *)(<base> + 0x32AC);`) preserves the `addiu $v1, $a0, 0x6d0` + `0x170($v1)`
//! addressing; reloading `__val = *(volatile f32 *)(<base> + 0x32AC);` inside the `if` body emits
//! the target's second `lwc1` in `$f0`; dropping an unused 8-byte frame pad (`u8 temp[8];`) keeps
//! the stack frame unchanged; and widening a preceding unused-result `void` callee prototype to
//! `u16` keeps `$v0` occupied at the call site so IDO allocates `__subptr` to `$v1`.
//! Measured 435 -> 0 in one step on `func_80322BB0` (`aero-fighters-assaul`).

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_subptr_volatile_reload";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 117,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const HEX_OR_DEC: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";

/// Find a matching `}` for an opening `{` at `open` in `chars`.
fn find_matching_brace(chars: &[char], open: usize) -> Option<usize> {
    if open >= chars.len() || chars[open] != '{' {
        return None;
    }
    let mut depth = 0usize;
    for (idx, &ch) in chars.iter().enumerate().skip(open) {
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(idx);
            }
        }
    }
    None
}

/// Find an unused 8-byte padding array declaration inside `body`, e.g. `u8 temp[8];` or `s32 pad[2];`.
/// Returns `(abs_line_start, abs_line_end_with_newline)` in `source`.
fn find_unused_8byte_pad(body: &[char], body_start: usize) -> Option<(usize, usize)> {
    let pad_rx = re_m(&format!(
        r"^[ \t]*(?:(?:u8|s8|char)[ \t]+({IDENT})[ \t]*\[[ \t]*(?:8|0x8)[ \t]*\]|(?:u32|s32|int|f32)[ \t]+({IDENT})[ \t]*\[[ \t]*(?:2|0x2)[ \t]*\])[ \t]*;[ \t]*\n"
    ));
    for m in finditer(&pad_rx, body, 0, body.len()) {
        let (ls, le) = span(&m, 0);
        let name: String = if !group(body, &m, 1).is_empty() {
            group(body, &m, 1).iter().collect()
        } else {
            group(body, &m, 2).iter().collect()
        };
        if name.is_empty() {
            continue;
        }
        let use_rx = re(&format!(r"\b{name}\b"));
        let uses = finditer(&use_rx, body, 0, body.len());
        if uses.len() == 1 {
            return Some((body_start + ls, body_start + le));
        }
    }
    None
}

/// Find a `void <callee>(...);` prototype in `prefix` for the standalone call immediately
/// preceding `pos` in `body`. Returns `(ret_start, ret_end)` covering `void` in `source`.
fn find_preceding_void_call_proto(
    prefix: &[char],
    body: &[char],
    pos: usize,
) -> Option<(usize, usize)> {
    // Look at the non-empty line immediately preceding `pos`.
    let before: String = body[..pos].iter().collect();
    let prev_line = before.lines().rev().find(|l| !l.trim().is_empty())?.trim();
    let call_rx = re(&format!(r"^({IDENT})\s*\([^;]*\)\s*;$"));
    let prev_chars = cs(prev_line);
    let cm = call_rx.search(&prev_chars, 0)?;
    let callee: String = group(&prev_chars, &cm, 1).iter().collect();
    let proto_rx = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?(void)[ \t]+{callee}[ \t]*\([^;\n]*\)[ \t]*;"
    ));
    let pm = proto_rx.search(prefix, 0)?;
    Some(span(&pm, 1))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body_start = part.opening + 1;
    let body_end = part.end - 1;
    let body = &part.clean[body_start..body_end];
    let prefix = &part.clean[..part.opening];

    // Match:
    //   <ptr> = <base_expr>;
    //   *(<ty> *)(<ptr> + <off1> + <off2>) = *(<ty> *)(<ptr> + <field_off>) <rhs_tail>;
    //   [optional: <ptr> = <base_expr>;]
    //   if (<cond>) {
    let seq_rx = re_m(&format!(
        "{}{}{}{}",
        format!(r"^([ \t]*)({IDENT})[ \t]*=[ \t]*([^;\n]+);[ \t]*\n"),
        format!(r"[ \t]*\*\(({IDENT})[ \t]*\*\)\(\2[ \t]*\+[ \t]*({HEX_OR_DEC})[ \t]*\+[ \t]*({HEX_OR_DEC})\)[ \t]*=[ \t]*\*\(\4[ \t]*\*\)\(\2[ \t]*\+[ \t]*({HEX_OR_DEC})\)([^;\n]*);[ \t]*\n"),
        r"(?:[ \t]*\2[ \t]*=[ \t]*\3;[ \t]*\n)?",
        r"[ \t]*if[ \t]*\(([^\n{]+)\)[ \t]*\{"
    ));

    let unused_pad = find_unused_8byte_pad(body, body_start);

    let mut out = Vec::new();
    let mut seen: Vec<Vec<char>> = Vec::new();
    let mut push = |cand: Vec<char>| -> bool {
        if cand != source && !seen.contains(&cand) && out.len() < LIMIT {
            seen.push(cand.clone());
            out.push((cs(FAMILY), cand));
        }
        out.len() >= LIMIT
    };

    for m in finditer(&seq_rx, body, 0, body.len()) {
        let (m_start, m_end) = span(&m, 0);
        let indent: String = group(body, &m, 1).iter().collect();
        let ptr_var: String = group(body, &m, 2).iter().collect();
        let base_expr: String = group(body, &m, 3).iter().collect();
        let val_ty: String = group(body, &m, 4).iter().collect();
        let off1: String = group(body, &m, 5).iter().collect();
        let off2: String = group(body, &m, 6).iter().collect();
        let field_off: String = group(body, &m, 7).iter().collect();
        let rhs_tail: String = group(body, &m, 8).iter().collect();
        let cond_raw: String = group(body, &m, 9).iter().collect();

        // Find the closing `}` of the `if (...) { ... }`.
        let open_brace = m_end - 1;
        let Some(close_brace) = find_matching_brace(body, open_brace) else {
            continue;
        };
        let if_inner: String = body[open_brace + 1..close_brace].iter().collect();

        // Build the field read pattern `*(<ty> *)(<ptr> + <field_off>)` to locate in cond & if_inner.
        let field_read = format!("*({val_ty} *)({ptr_var} + {field_off})");
        if !cond_raw.contains(&field_read) || !if_inner.contains(&field_read) {
            continue;
        }

        let inlined_field_read = format!("*({val_ty} *)({base_expr} + {field_off})");
        let new_cond = cond_raw.replace(&field_read, &inlined_field_read);

        // Inside the `if` body, replace the field read with `__val`, and remaining `ptr_var` word
        // occurrences with `base_expr`.
        let body_stmt_lines: Vec<&str> = if_inner
            .lines()
            .filter(|l| !l.trim().is_empty())
            .collect();
        if body_stmt_lines.is_empty() {
            continue;
        }
        let ptr_word_rx = re(&format!(r"\b{ptr_var}\b"));
        let mut rewritten_if_lines = Vec::with_capacity(body_stmt_lines.len() + 1);
        rewritten_if_lines.push(format!(
            "{indent}        __val = *(volatile {val_ty} *)({base_expr} + {field_off});"
        ));
        for line in body_stmt_lines {
            let step1 = line.trim().replace(&field_read, "__val");
            let step1_chars = cs(&step1);
            let mut edits_line = Vec::new();
            for pm in finditer(&ptr_word_rx, &step1_chars, 0, step1_chars.len()) {
                let (ps, pe) = span(&pm, 0);
                edits_line.push((ps, pe, cs(&base_expr)));
            }
            let step2: String = edit(&step1_chars, &edits_line).into_iter().collect();
            rewritten_if_lines.push(format!("{indent}        {step2}"));
        }

        let block = format!(
            "{indent}{{\n\
             {indent}    u8 *__subptr = {base_expr} + {off1};\n\
             {indent}    {val_ty} __val = *({val_ty} *)({base_expr} + {field_off});\n\
             {indent}    *({val_ty} *)(__subptr + {off2}) = __val{rhs_tail};\n\
             {indent}    if ({new_cond}) {{\n\
             {}\n\
             {indent}    }}\n\
             {indent}}}",
            rewritten_if_lines.join("\n")
        );

        let abs_start = body_start + m_start;
        let abs_end = body_start + close_brace + 1;
        let block_edit = (abs_start, abs_end, cs(&block));
        let void_proto = find_preceding_void_call_proto(prefix, body, m_start);

        // 1. Full combined variant (block + pad removal + void->u16 proto) when applicable.
        if let (Some((ps, pe)), Some((vs, ve))) = (unused_pad, void_proto) {
            if push(edit(
                source,
                &[(vs, ve, cs("u16")), (ps, pe, vec![]), block_edit.clone()],
            )) {
                break;
            }
        }
        // 2. Block + void->u16 proto (when no unused pad exists).
        if let Some((vs, ve)) = void_proto {
            if push(edit(source, &[(vs, ve, cs("u16")), block_edit.clone()])) {
                break;
            }
        }
        // 3. Block + pad removal (when no preceding void proto exists).
        if let Some((ps, pe)) = unused_pad {
            if push(edit(source, &[(ps, pe, vec![]), block_edit.clone()])) {
                break;
            }
        }
        // 4. Plain block rewrite alone.
        if push(edit(source, &[block_edit])) {
            break;
        }
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_subptr_volatile_reload.variants" => {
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
    fn rewrites_subptr_store_volatile_reload_pad_and_void_proto() {
        let before = "\
void func_802AFFF8(void *, f32);
void func_803096C0(f32);

s32 func_80322BB0(u8 *arg0, f32 arg1) {
    u8 *temp_a0;
    u8 temp[8];

    if (*(u8 *)(arg0 + 0x5451) == 0) {
        *(u8 *)(arg0 + 0x5451) = 1;
        func_803096C0(arg1);
        temp_a0 = *(u8 **)(arg0 + 0x14);
        *(f32 *)(temp_a0 + 0x6D0 + 0x170) = *(f32 *)(temp_a0 + 0x32AC) - arg1;
        temp_a0 = *(u8 **)(arg0 + 0x14);
        if (*(f32 *)(temp_a0 + 0x32AC) < 3600.0f) {
            func_802AFFF8(temp_a0, *(f32 *)(temp_a0 + 0x32AC) + 60.0f);
        }
    }
    return 1;
}
";
        let out = variants(&cs(before), &cs("func_80322BB0"));
        assert!(!out.is_empty());
        let first: String = out[0].1.iter().collect();
        assert!(first.contains("u16 func_803096C0(f32);"));
        assert!(!first.contains("u8 temp[8];"));
        assert!(first.contains("u8 *__subptr = *(u8 **)(arg0 + 0x14) + 0x6D0;"));
        assert!(first.contains("f32 __val = *(f32 *)(*(u8 **)(arg0 + 0x14) + 0x32AC);"));
        assert!(first.contains("*(f32 *)(__subptr + 0x170) = __val - arg1;"));
        assert!(first.contains("__val = *(volatile f32 *)(*(u8 **)(arg0 + 0x14) + 0x32AC);"));
        assert!(first.contains("func_802AFFF8(*(u8 **)(arg0 + 0x14), __val + 60.0f);"));
    }

    #[test]
    fn skips_when_guard_does_not_reread_same_field() {
        let before = "\
s32 f(u8 *arg0, f32 arg1) {
    u8 *p;
    p = *(u8 **)(arg0 + 0x14);
    *(f32 *)(p + 0x6D0 + 0x170) = *(f32 *)(p + 0x32AC) - arg1;
    if (*(f32 *)(p + 0x100) < 3600.0f) {
        *(f32 *)(p + 0x100) = 0.0f;
    }
    return 1;
}
";
        assert!(variants(&cs(before), &cs("f")).is_empty());
    }
}
