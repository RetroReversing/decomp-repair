//! A local pointer set once to the address of an indexed element (`p = &arr[idx];` or
//! `p = &arg0->slots[idx];`), written as direct indexed accesses (`arg0->slots[idx].field`) at
//! each use with the pointer local and its assignment dropped.
//!
//! Why (IDO 7.1 `-O2`, measured): IDO reserves a stack slot for every declared pointer local even
//! when uopt already spills the common subexpression `&arg0->slots[idx]` across a call. Keeping
//! `Slot *temp_v1 = &arg0->slots[var_s0];` pushes the stack frame 8 bytes larger (`0x30` vs
//! target `0x28`) and shifts the spill slot (`0x24($sp)` vs `0x20($sp)`). Writing
//! `arg0->slots[var_s0].field` directly lets IDO CSE the address into `$v1` and spill it to
//! `0x20($sp)` with frame `0x28`.
//!
//! Case: `aero-fighters-assaul` `func_80301C74` (59 insns, IDO 7.1 `-O2 -mips2 -G 0`):
//! `Slot *temp_v1; ... temp_v1 = &arg0->slots[var_s0];` scored 12 (12 stack-offset rows);
//! inlining `temp_v1` back to `arg0->slots[var_s0].mX` takes it from 12 -> 0 (byte-identical).
use super::csource::{blank, find};
use super::float_mul_global_array_factor::{occurrences, skip_ws, skip_ws_back};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "indexed_element_pointer_inline",
    families: &["indexed_element_pointer_inline"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "indexed_element_pointer_inline";

/// Find a standalone pointer local declaration `T *name;` (or `struct T *name;`) in `masked[from..to]`.
fn pointer_declaration(masked: &[char], name: &str, from: usize, to: usize) -> Option<(usize, usize)> {
    let rx = re_m(&format!(
        r"^[ \t]*(?:register[ \t]+)?(?:const[ \t]+)?(?:struct[ \t]+)?[A-Za-z_][A-Za-z0-9_]*[ \t]*\*+[ \t]*\b{name}\b[ \t]*;[ \t]*\n"
    ));
    let m = finditer(&rx, masked, from, to).into_iter().next()?;
    Some((m[0].unwrap(), m[1].unwrap()))
}

/// True if `sym` is written to or address-taken anywhere in `masked[from..to]` (excluding `skip`).
fn is_modified(masked: &[char], sym: &[char], from: usize, to: usize, skip: usize) -> bool {
    occurrences(masked, sym, from, to).into_iter().any(|u| {
        if u == skip {
            return false;
        }
        let a = skip_ws(masked, u + sym.len());
        let b = skip_ws_back(masked, u);
        let op = a < masked.len() && masked[a] == '=' && masked.get(a + 1) != Some(&'=');
        let compound = a + 1 < masked.len()
            && matches!(masked[a], '+' | '-' | '*' | '/' | '|' | '&' | '^' | '<' | '>')
            && masked[a + 1] == '='
            || a + 1 < masked.len()
                && ((masked[a] == '+' && masked[a + 1] == '+')
                    || (masked[a] == '-' && masked[a + 1] == '-'))
            || b >= 2
                && ((masked[b - 1] == '+' && masked[b - 2] == '+')
                    || (masked[b - 1] == '-' && masked[b - 2] == '-'));
        let addr = b > 0 && masked[b - 1] == '&' && !(b > 1 && masked[b - 2] == '&');
        op || compound || addr
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let masked = blank(source);
    let Some(body) = (fs..fe).find(|&k| masked[k] == '{') else {
        return vec![];
    };

    // Match `p = &BASE[IDX];` on its own line.
    // BASE: identifier or simple member chain `a->b` / `a.b`.
    // IDX: simple expression without calls or assignments (identifiers, numbers, member accesses, +, -, <<, >>).
    let assign_rx = re_m(
        r"^[ \t]*([A-Za-z_][A-Za-z0-9_]*)[ \t]*=[ \t]*&[ \t]*([A-Za-z_][A-Za-z0-9_]*(?:(?:->|\.)[A-Za-z_][A-Za-z0-9_]*)*)[ \t]*\[([^\[\];=(){},]+)\][ \t]*;[ \t]*\n",
    );
    let ident_rx = re(r"[A-Za-z_][A-Za-z0-9_]*");

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for m in finditer(&assign_rx, &masked, body, fe) {
        let local: String = group(source, &m, 1).iter().collect();
        let base_expr: String = group(source, &m, 2).iter().collect();
        let idx_expr: String = group(source, &m, 3).iter().collect::<String>().trim().to_string();
        if idx_expr.is_empty() || idx_expr.contains("++") || idx_expr.contains("--") {
            continue;
        }
        let assign_start = m[0].unwrap();
        let assign_end = m[1].unwrap();
        let lhs_pos = m[2].unwrap();

        // Must be a standalone pointer local declared before the assignment.
        let Some((decl_start, decl_end)) = pointer_declaration(&masked, &local, body, assign_start) else {
            continue;
        };

        let local_chars: Vec<char> = local.chars().collect();
        // `local` must not be modified or address-taken anywhere else in the function.
        if is_modified(&masked, &local_chars, body, fe, lhs_pos) {
            continue;
        }

        // Collect all uses of `local` outside its declaration and assignment.
        let uses: Vec<usize> = occurrences(&masked, &local_chars, body, fe)
            .into_iter()
            .filter(|&u| !(u >= decl_start && u < decl_end) && !(u >= assign_start && u < assign_end))
            .collect();
        if uses.is_empty() {
            continue;
        }
        // Every use must be after the assignment (no use before initialization).
        if uses.iter().any(|&u| u < assign_end) {
            continue;
        }
        let last_use = *uses.last().unwrap();

        // Root identifier of `base_expr` and all identifiers in `idx_expr` must not be modified
        // between `assign_end` and `last_use` (and must not equal `local`).
        let base_root = base_expr
            .split(|c| c == '-' || c == '.')
            .next()
            .unwrap_or("");
        if base_root.is_empty() || base_root == local {
            continue;
        }
        let base_root_chars: Vec<char> = base_root.chars().collect();
        if is_modified(&masked, &base_root_chars, assign_end, last_use, usize::MAX) {
            continue;
        }
        let idx_chars: Vec<char> = idx_expr.chars().collect();
        let mut idx_ok = true;
        for im in finditer(&ident_rx, &idx_chars, 0, idx_chars.len()) {
            let id = &idx_chars[im[0].unwrap()..im[1].unwrap()];
            if id == local_chars.as_slice()
                || is_modified(&masked, id, assign_end, last_use, usize::MAX)
            {
                idx_ok = false;
                break;
            }
        }
        if !idx_ok {
            continue;
        }

        // Build edits: delete declaration and assignment; rewrite `p->` to `BASE[IDX].` and
        // any standalone `p` to `(&BASE[IDX])`. Require at least one `p->` use.
        let elem_expr = format!("{base_expr}[{idx_expr}]");
        let dot_rep: Vec<char> = format!("{elem_expr}.").chars().collect();
        let ptr_rep: Vec<char> = format!("(&{elem_expr})").chars().collect();

        let mut edits: Vec<(usize, usize, Vec<char>)> = vec![
            (decl_start, decl_end, vec![]),
            (assign_start, assign_end, vec![]),
        ];
        let mut arrow_uses = 0usize;
        for &u in &uses {
            let after = skip_ws(&masked, u + local_chars.len());
            if after + 1 < masked.len() && masked[after] == '-' && masked[after + 1] == '>' {
                arrow_uses += 1;
                edits.push((u, after + 2, dot_rep.clone()));
            } else {
                edits.push((u, u + local_chars.len(), ptr_rep.clone()));
            }
        }
        if arrow_uses == 0 {
            continue;
        }

        edits.sort_by_key(|e| e.0);
        if edits.windows(2).any(|w| w[0].1 > w[1].0) {
            continue;
        }
        let mut next = source.to_vec();
        for (s, e, rep) in edits.into_iter().rev() {
            next.splice(s..e, rep);
        }
        if next != source && !out.iter().any(|(_, t)| *t == next) {
            out.push((cs(FAMILY), next));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indexed_element_pointer_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"))
            .into_iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    const SRC_MEMBER_ARRAY: &str = "\
typedef struct { f32 m0; s32 m18; s16 m1C; } Slot;
typedef struct { Slot slots[256]; u8 m2020; } Pool;
typedef struct { f32 m0; u8 m4; } Ref;

s32 f(Pool *arg0, Ref *arg1, s32 arg2, s32 arg3) {
    u8 var_s0;
    Slot *temp_v1;

    var_s0 = get_slot();
    if (var_s0 == 0xFF) {
        if (arg0->m2020 == 0xFF) {
            return 0;
        }
        var_s0 = arg0->m2020;
    }
    temp_v1 = &arg0->slots[var_s0];
    temp_v1->m0 = (f32)get_time(0);
    temp_v1->m1C = (s16)arg2;
    temp_v1->m18 = arg3;
    arg1->m4 = var_s0;
    arg1->m0 = temp_v1->m0;
    return 1;
}
";

    #[test]
    fn inlines_struct_member_array_element_pointer() {
        let out = texts(SRC_MEMBER_ARRAY);
        assert_eq!(out.len(), 1, "{out:?}");
        let t = &out[0];
        assert!(!t.contains("temp_v1"), "{t}");
        assert!(t.contains("arg0->slots[var_s0].m0 = (f32)get_time(0);"), "{t}");
        assert!(t.contains("arg0->slots[var_s0].m1C = (s16)arg2;"), "{t}");
        assert!(t.contains("arg0->slots[var_s0].m18 = arg3;"), "{t}");
        assert!(t.contains("arg1->m0 = arg0->slots[var_s0].m0;"), "{t}");
    }

    #[test]
    fn inlines_direct_array_element_pointer_and_standalone_use() {
        let src = "\
typedef struct { s32 x; } Elem;
void f(Elem *arr, s32 i) {
    Elem *p;
    p = &arr[i];
    p->x = 1;
    touch(p);
}
";
        let out = texts(src);
        assert_eq!(out.len(), 1, "{out:?}");
        let t = &out[0];
        assert!(!t.contains("Elem *p;"), "{t}");
        assert!(t.contains("arr[i].x = 1;"), "{t}");
        assert!(t.contains("touch((&arr[i]));"), "{t}");
    }

    #[test]
    fn skips_when_index_modified_after_assignment() {
        let src = "\
typedef struct { s32 x; } Elem;
void f(Elem *arr, s32 i) {
    Elem *p;
    p = &arr[i];
    i++;
    p->x = 1;
}
";
        assert!(texts(src).is_empty(), "{:?}", texts(src));
    }

    #[test]
    fn skips_when_pointer_reassigned() {
        let src = "\
typedef struct { s32 x; } Elem;
void f(Elem *arr, s32 i, s32 j) {
    Elem *p;
    p = &arr[i];
    p->x = 1;
    p = &arr[j];
    p->x = 2;
}
";
        assert!(texts(src).is_empty(), "{:?}", texts(src));
    }
}
