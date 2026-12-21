//! Rust-only repair: strip a spurious inner pointer dereference from an indirect/vtable
//! function-pointer call cast.
//!
//! ```text
//! (*(void (**)(void *, void *))(*(u8 **)((u8 *)vt + 0x14)))(obj, arg);
//! ->
//! (*(void (**)(void *, void *))((u8 *)vt + 0x14))(obj, arg);
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, `func_802AF580` in Aero Fighters Assault):
//! A function-pointer-pointer cast `*(RET (**)(PARAMS))(...)` already dereferences the table
//! slot once. When a saved draft or earlier rewrite leaves an inner `*(u8 **)` / `*(void **)`
//! dereference inside it, the compiler emits two loads (`lw $t4, 0x14($v1); lw $t9, ($t4); jalr $t9`)
//! instead of one (`lw $t9, 0x14($v1); jalr $t9`). Stripping the extra inner pointer dereference
//! dropped `func_802AF580` from score 465 to 65 (and combined with stack-home ordering and
//! `ido_global_compare_local_assign` to 0).
use super::aero_text::{match_close, text, trim_span};
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "indirect_call_double_deref_strip",
    families: &["indirect_call_double_deref_strip"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "indirect_call_double_deref_strip";
const LIMIT: usize = 8;

fn skip_ws(t: &[char], mut at: usize) -> usize {
    while at < t.len() && t[at].is_whitespace() {
        at += 1;
    }
    at
}

fn rskip_ws(t: &[char], mut at: usize) -> Option<usize> {
    while at > 0 {
        at -= 1;
        if !t[at].is_whitespace() {
            return Some(at);
        }
    }
    None
}

/// Find matching `(` walking backwards from just before `pos` inside the cast type.
fn find_cast_open(t: &[char], pos: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = pos;
    while i > 0 {
        i -= 1;
        match t[i] {
            ')' => depth += 1,
            '(' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            ';' | '{' | '}' => return None,
            _ => {}
        }
    }
    None
}

fn find_edits(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize, Vec<char>)> {
    let needle = ['(', '*', '*', ')', '('];
    let mut edits = Vec::new();
    let mut i = opening;
    while i + needle.len() <= end {
        if clean[i..i + needle.len()] != needle {
            i += 1;
            continue;
        }
        let params_open = i + 4;
        let Some(params_close) = match_close(clean, params_open) else {
            i += 1;
            continue;
        };
        let cast_close = skip_ws(clean, params_close + 1);
        if cast_close >= end || clean[cast_close] != ')' {
            i += 1;
            continue;
        }
        let Some(cast_open) = find_cast_open(clean, i) else {
            i += 1;
            continue;
        };
        let Some(star_before) = rskip_ws(clean, cast_open) else {
            i += 1;
            continue;
        };
        if clean[star_before] != '*' {
            i += 1;
            continue;
        }
        let op_open = skip_ws(clean, cast_close + 1);
        if op_open >= end || clean[op_open] != '(' {
            i += 1;
            continue;
        }
        let Some(op_close) = match_close(clean, op_open) else {
            i += 1;
            continue;
        };
        if op_close >= end {
            i += 1;
            continue;
        }
        let (ia, ib) = trim_span(clean, op_open + 1, op_close);
        if ia >= ib || clean[ia] != '*' {
            i = op_close + 1;
            continue;
        }
        let inner_ty_open = skip_ws(clean, ia + 1);
        if inner_ty_open >= ib || clean[inner_ty_open] != '(' {
            i = op_close + 1;
            continue;
        }
        let Some(inner_ty_close) = match_close(clean, inner_ty_open) else {
            i = op_close + 1;
            continue;
        };
        if inner_ty_close >= ib {
            i = op_close + 1;
            continue;
        }
        let inner_ty = text(clean, inner_ty_open + 1, inner_ty_close);
        let inner_ty_trimmed = inner_ty.trim();
        if !inner_ty_trimmed.ends_with('*')
            || inner_ty_trimmed.contains('(')
            || inner_ty_trimmed.contains(')')
        {
            i = op_close + 1;
            continue;
        }
        let (ea, eb) = trim_span(clean, inner_ty_close + 1, ib);
        if ea >= eb {
            i = op_close + 1;
            continue;
        }
        let replacement = if clean[ea] == '(' && match_close(clean, ea) == Some(eb - 1) {
            clean[ea..eb].to_vec()
        } else {
            let mut r = Vec::with_capacity(eb - ea + 2);
            r.push('(');
            r.extend_from_slice(&clean[ea..eb]);
            r.push(')');
            r
        };
        edits.push((op_open, op_close + 1, replacement));
        i = op_close + 1;
    }
    edits
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let edits = find_edits(&part.clean, part.opening, part.end);
    if edits.is_empty() {
        return vec![];
    }
    let mut out = Vec::new();
    if edits.len() > 1 {
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    for e in edits.into_iter().take(LIMIT) {
        out.push((cs(FAMILY), edit(source, &[e])));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indirect_call_double_deref_strip.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"))
            .iter()
            .map(|v| v.1.iter().collect())
            .collect()
    }

    #[test]
    fn strips_inner_double_deref_on_vtable_call() {
        let src = "void f(u8 *obj, void *sp38) {\n    void *vt = *(void **)(obj + 0xD8);\n    (*(void (**)(void *, void *))(*(u8 **)((u8 *)vt + 0x14)))(obj + *(s16 *)((u8 *)vt + 0x10), sp38);\n}\n";
        let v = all(src);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(
            v[0].contains("(*(void (**)(void *, void *))((u8 *)vt + 0x14))(obj + *(s16 *)((u8 *)vt + 0x10), sp38);"),
            "{}",
            v[0]
        );
    }

    #[test]
    fn wraps_unparenthesized_inner_expr() {
        let src = "void f(void *slot, void *a) {\n    (*(s32 (**)(void *))(*(void **)slot))(a);\n}\n";
        let v = all(src);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("(*(s32 (**)(void *))(slot))(a);"), "{}", v[0]);
    }

    #[test]
    fn ignores_single_deref_indirect_call() {
        let src = "void f(u8 *obj, void *sp38) {\n    void *vt = *(void **)(obj + 0xD8);\n    (*(void (**)(void *, void *))((u8 *)vt + 0x14))(obj + *(s16 *)((u8 *)vt + 0x10), sp38);\n}\n";
        assert!(all(src).is_empty());
    }

    #[test]
    fn combines_multiple_sites_first() {
        let src = "void f(u8 *vt, void *a) {\n    (*(void (**)(void *))(*(u8 **)((u8 *)vt + 0x14)))(a);\n    (*(void (**)(void *))(*(void **)((u8 *)vt + 0x1C)))(a);\n}\n";
        let v = all(src);
        assert_eq!(v.len(), 3, "{v:?}");
        assert!(v[0].contains("((u8 *)vt + 0x14))") && v[0].contains("((u8 *)vt + 0x1C))"), "{}", v[0]);
    }
}
