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
//! Also `p = &T[j][i];` set in each arm of a switch and read there as `*p` (`if (*p < 0x46) { *p += 10; }`), every
//! arm in one child, each use written with its own arm's element: an N64 menu routine (SN GCC 2.7.2 `-O2`) built the
//! address `fade + i` then `+ j*3` and kept it across the arm's stores with the pointer, where the target computes the
//! subscript's own `(j*3 + fade) + i` after them (2660 -> 0).
//!
//! Case: `aero-fighters-assaul` `func_80301C74` (59 insns, IDO 7.1 `-O2 -mips2 -G 0`):
//! `Slot *temp_v1; ... temp_v1 = &arg0->slots[var_s0];` scored 12 (12 stack-offset rows);
//! inlining `temp_v1` back to `arg0->slots[var_s0].mX` takes it from 12 -> 0 (byte-identical).
use super::csource::{blank, find};
use super::integer_repair_support::dominates;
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

/// Whether the occurrence at `u` is the operand of a unary `*` (`*p = 0`, `if (*p)`): a write there is to the element.
fn dereferenced(masked: &[char], u: usize) -> bool {
    let before = skip_ws_back(masked, u);
    before > 0 && masked[before - 1] == '*' && {
        let operand = skip_ws_back(masked, before - 1);
        operand == 0 || !(masked[operand - 1].is_alphanumeric() || matches!(masked[operand - 1], '_' | ')' | ']'))
    }
}

/// True if `sym` is written to or address-taken anywhere in `masked[from..to]` (excluding `skip`).
fn is_modified(masked: &[char], sym: &[char], from: usize, to: usize, skip: usize) -> bool {
    modified(masked, sym, from, to, skip, false)
}

/// `is_modified`, with `through` the writes through `*sym` not counted.
fn modified(masked: &[char], sym: &[char], from: usize, to: usize, skip: usize, through: bool) -> bool {
    occurrences(masked, sym, from, to).into_iter().any(|u| {
        if u == skip || through && dereferenced(masked, u) {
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

/// One `p = &BASE[IDX]...;` line: its span (newline included), where `p` starts, just past its `;`, and the element.
struct Assignment {
    start: usize,
    end: usize,
    lhs: usize,
    stmt_end: usize,
    base: String,
    element: String,
    indices: Vec<String>,
}

/// Whether `id` is a parameter of the function (in `masked[fs..body]`) or a local declared in its body.
fn local_or_parameter(masked: &[char], id: &str, fs: usize, body: usize, fe: usize) -> bool {
    let word = re(&format!(r"\b{id}\b"));
    word.search(&masked[fs..body], 0).is_some()
        || re_m(&format!(r"^[ \t]*(?:register[ \t]+)?[A-Za-z_][\w \t]*?[ \t*]{id}[ \t]*[;=,\[]")).search(&masked[body..fe], 0).is_some()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let masked = blank(source);
    let Some(body) = (fs..fe).find(|&k| masked[k] == '{') else {
        return vec![];
    };

    // `p = &BASE[IDX];` (or `&BASE[I][J]`) on its own line. BASE: an identifier or a member chain `a->b` / `a.b`; each
    // index a simple expression (identifiers, numbers, members, `+ - << >>`), no call or assignment.
    let assign_rx = re_m(
        r"^[ \t]*([A-Za-z_][A-Za-z0-9_]*)[ \t]*=[ \t]*&[ \t]*([A-Za-z_][A-Za-z0-9_]*(?:(?:->|\.)[A-Za-z_][A-Za-z0-9_]*)*)[ \t]*((?:\[[^\[\];=(){},]+\][ \t]*)+);[ \t]*\n",
    );
    let index_rx = re(r"\[([^\[\]]+)\]");
    let ident_rx = re(r"[A-Za-z_][A-Za-z0-9_]*");

    let mut by_local: Vec<(String, Vec<Assignment>)> = Vec::new();
    for m in finditer(&assign_rx, &masked, body, fe) {
        let local: String = group(source, &m, 1).iter().collect();
        let base: String = group(source, &m, 2).iter().collect();
        let subscripts = group(source, &m, 3);
        let mut indices = Vec::new();
        for im in finditer(&index_rx, subscripts, 0, subscripts.len()) {
            indices.push(group(subscripts, &im, 1).iter().collect::<String>().trim().to_string());
        }
        let element = format!("{base}{}", indices.iter().map(|i| format!("[{i}]")).collect::<String>());
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let stmt_end = (start..end).rev().find(|&k| masked[k] == ';').map_or(end, |k| k + 1);
        let assignment = Assignment { start, end, lhs: m[2].unwrap(), stmt_end, base, element, indices };
        match by_local.iter_mut().find(|(l, _)| *l == local) {
            Some((_, list)) => list.push(assignment),
            None => by_local.push((local, vec![assignment])),
        }
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    'local: for (local, assignments) in by_local {
        if assignments.iter().any(|a| a.indices.iter().any(|i| i.is_empty() || i.contains("++") || i.contains("--"))) {
            continue;
        }
        let first = assignments[0].start;
        // Must be a standalone pointer local declared before the assignment.
        let Some((decl_start, decl_end)) = pointer_declaration(&masked, &local, body, first) else {
            continue;
        };
        let local_chars: Vec<char> = local.chars().collect();
        // Assigned nowhere but these lines, its address never taken.
        let mut from = body;
        for a in &assignments {
            if modified(&masked, &local_chars, from, a.start, usize::MAX, true) {
                continue 'local;
            }
            from = a.stmt_end;
        }
        if modified(&masked, &local_chars, from, fe, usize::MAX, true) {
            continue;
        }
        let uses: Vec<usize> = occurrences(&masked, &local_chars, body, fe)
            .into_iter()
            .filter(|&u| !(u >= decl_start && u < decl_end) && !assignments.iter().any(|a| u >= a.start && u < a.end))
            .collect();
        if uses.is_empty() || uses.iter().any(|&u| u < assignments[0].end) {
            continue;
        }

        let mut edits: Vec<(usize, usize, Vec<char>)> = vec![(decl_start, decl_end, vec![])];
        for a in &assignments {
            edits.push((a.start, a.end, vec![]));
        }
        let mut element_uses = 0usize;
        for &u in &uses {
            // The element a use reads is the one the last assignment before it chose, so that assignment must run on every
            // path to the use (#5e64: `p = &T[j][i];` in each arm of a switch, read in the same arm), and nothing the
            // element's address is made of may change on the way: indices that are locals or parameters never written
            // there nor addressed, and a base that is a file-scope array or such a local.
            let Some(owner) = assignments.iter().rev().find(|a| a.end <= u) else { continue 'local };
            if !dominates(&masked, owner.lhs, owner.stmt_end, u) {
                continue 'local;
            }
            let root = owner.base.split(['-', '.']).next().unwrap_or("").to_string();
            if root.is_empty() || root == local {
                continue 'local;
            }
            let root_chars: Vec<char> = root.chars().collect();
            let array = re_m(&format!(r"^[ \t]*(?:extern[ \t]+)?[A-Za-z_][\w \t]*?[ \t]{root}[ \t]*\[")).search(&masked[..fs], 0).is_some();
            if !array && (!local_or_parameter(&masked, &root, fs, body, fe) || is_modified(&masked, &root_chars, owner.end, u, usize::MAX)) {
                continue 'local;
            }
            for index in &owner.indices {
                let chars: Vec<char> = index.chars().collect();
                for im in finditer(&ident_rx, &chars, 0, chars.len()) {
                    let id: String = chars[im[0].unwrap()..im[1].unwrap()].iter().collect();
                    let id_chars: Vec<char> = id.chars().collect();
                    if id == local
                        || !local_or_parameter(&masked, &id, fs, body, fe)
                        || is_modified(&masked, &id_chars, owner.end, u, usize::MAX)
                        || super::integer_repair_support::address_taken(&masked[body..fe], &id_chars)
                    {
                        continue 'local;
                    }
                }
            }
            // `p->m` is `ELEM.m`, `*p` is `ELEM`, `p[k]` is not rewritten, and `p` alone is `(&ELEM)`.
            let after = skip_ws(&masked, u + local_chars.len());
            let before = skip_ws_back(&masked, u);
            if after + 1 < masked.len() && masked[after] == '-' && masked[after + 1] == '>' {
                element_uses += 1;
                edits.push((u, after + 2, format!("{}.", owner.element).chars().collect()));
            } else if masked.get(after) == Some(&'[') {
                continue 'local;
            } else if dereferenced(&masked, u) {
                element_uses += 1;
                edits.push((before - 1, u + local_chars.len(), owner.element.chars().collect()));
            } else {
                edits.push((u, u + local_chars.len(), format!("(&{})", owner.element).chars().collect()));
            }
        }
        if element_uses == 0 {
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
    fn a_pointer_set_twice_is_each_element_where_it_points_there() {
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
        assert_eq!(texts(src), ["typedef struct { s32 x; } Elem;\nvoid f(Elem *arr, s32 i, s32 j) {\n    arr[i].x = 1;\n    arr[j].x = 2;\n}\n"]);
    }

    const ARMS: &str = "\
extern u8 T[][3];
void f(s32 c, s32 a) {
    s32 j;
    s32 i;
    u8 *p;

    j = g();
    i = h();
    switch (c) {
    case 0:
        p = &T[j][i];
        if (*p < 0x46) {
            *p += 10;
        } else {
            *p = 0x50;
        }
        break;
    case 1:
        p = &T[i][j];
        *p = 0x80;
        break;
    }
}
";

    #[test]
    fn an_element_pointer_set_in_each_arm_is_that_arms_element_at_each_use() {
        let out = texts(ARMS);
        assert_eq!(out.len(), 1, "{out:?}");
        let want = ARMS
            .replace("    u8 *p;\n", "")
            .replace("        p = &T[j][i];\n", "")
            .replace("        p = &T[i][j];\n", "")
            .replace("if (*p < 0x46) {\n            *p += 10;\n        } else {\n            *p = 0x50;", "if (T[j][i] < 0x46) {\n            T[j][i] += 10;\n        } else {\n            T[j][i] = 0x50;")
            .replace("*p = 0x80;", "T[i][j] = 0x80;");
        assert_eq!(out[0], want);
    }

    #[test]
    fn an_element_pointer_is_kept_where_its_element_could_differ() {
        let none = |src: String| assert!(texts(&src).is_empty(), "{src}\n{:?}", texts(&src));
        // read after the switch: either arm's element, or none
        none(ARMS.replace("    }\n}\n", "    }\n    k(*p);\n}\n"));
        // a `case` that falls into another arm's reads
        none(ARMS.replace("        break;\n    case 1:\n        p = &T[i][j];\n        *p = 0x80;", "    case 1:\n        *p = 0x80;"));
        // an index changed between, a global index, a subscripted pointer
        none(ARMS.replace("        if (*p < 0x46) {", "        i++;\n        if (*p < 0x46) {"));
        none(ARMS.replace("p = &T[j][i];", "p = &T[gJ][i];"));
        none(ARMS.replace("*p = 0x80;", "p[1] = 0x80;"));
        // an index whose address is taken
        none(ARMS.replace("    i = h();\n", "    i = h();\n    m(&i);\n"));
    }
}
