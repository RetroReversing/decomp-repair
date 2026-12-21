//! Collapse a pair of address-adjacent `extern` scalar globals (`D_<HEX>` and
//! `D_<HEX+size>`) into a tentative (non-`extern`, uninitialized) two-field
//! struct definition accessed through a function-local pointer:
//!
//! ```c
//! typedef struct { u8 field_0; u8 field_1; } __repair_tentative_D_8024E750;
//! __repair_tentative_D_8024E750 D_8024E750;
//! ...
//! __repair_tentative_D_8024E750 *__ptr_D_8024E750 = &D_8024E750;
//! __ptr_D_8024E750->field_0 = ...;
//! __ptr_D_8024E750->field_1 = ...;
//! ```
//!
//! Hypothesis (not confirmed in IDO source, which is proprietary): under IDO
//! 7.1/5.3 `-O2`, two separate `extern` scalar globals emit a separate
//! `lui $at, %hi(sym)` before each store, while an `extern` struct causes
//! `uopt` to CSE its address into a register (`lui $v1; addiu $v1`) or still
//! emit two `lui $at` instructions when accessed through a local pointer. A
//! tentative definition (`Struct D_X;`) accessed through a local pointer
//! (`Struct *p = &D_X;`) keeps the `$at`-based stores and lets `as1` elide the
//! second `lui $at` across adjacent fields (observed on `func_8021EB98` in
//! `aero-fighters-assaul`: 100 -> 0).
//!
//! The same pair is also offered without the pointer, as family
//! `tentative_global_pair_direct` (`D_X.field_0 = ...; D_X.field_1 = ...;`).
//! IDO `-O1` has no `uopt`, so nothing CSEs the struct's address into a
//! register there, and a function-local pointer only costs a frame slot and a
//! load: an `-O1` display-list setter (IDO 5.3, 42 instructions) whose target
//! stores two adjacent bytes through one `lui $at` scored 160 with two
//! `extern s8` globals, 160 with an `extern` struct, 965 with an `extern u8 [2]`,
//! no better through the pointer, and 0 with the tentative struct written
//! directly. As above, that `as1` shares `%hi` only for a symbol defined in the
//! unit is a hypothesis drawn from these probes, not read in IDO's source.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "tentative_global_pair_struct",
    families: &["tentative_global_pair_struct", "tentative_global_pair_direct"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 4;

struct ExternDecl {
    start: usize,
    end: usize,
    indent: String,
    ty: String,
    size: u64,
    sym: String,
    addr: u64,
}

fn scalar_size(ty: &str) -> Option<u64> {
    match ty {
        "u8" | "s8" => Some(1),
        "u16" | "s16" => Some(2),
        "u32" | "s32" | "f32" => Some(4),
        _ => None,
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn contains_ident(text: &[char], ident: &str) -> bool {
    let needle: Vec<char> = ident.chars().collect();
    let n = needle.len();
    if n == 0 || text.len() < n {
        return false;
    }
    for i in 0..=text.len() - n {
        if &text[i..i + n] == needle.as_slice() {
            let prev_ok = i == 0 || !is_ident_char(text[i - 1]);
            let next_ok = i + n == text.len() || !is_ident_char(text[i + n]);
            if prev_ok && next_ok {
                return true;
            }
        }
    }
    false
}

/// Collect edits to rewrite all references to `sym` (and optional `__base_<sym>`)
/// inside `body` (`source[body_start..body_end]`) into `replacement`.
/// Returns `None` if an unsafe use (such as `&sym` outside `__base_<sym> = &sym;`,
/// or pointer arithmetic on `__base_<sym>`) is found.
pub(crate) fn collect_symbol_edits(
    source: &[char],
    body_start: usize,
    body_end: usize,
    ty: &str,
    sym: &str,
    replacement: &str,
    edits: &mut Vec<Edit>,
) -> Option<usize> {
    let body = &source[body_start..body_end];
    let base_name = format!("__base_{sym}");
    let mut skip_ranges: Vec<(usize, usize)> = Vec::new();
    let mut count = 0usize;

    // Handle optional `__base_<sym>` scaffolding from earlier repair passes.
    if contains_ident(body, &base_name) {
        let b_esc: String = escape(&cs(&base_name)).iter().collect();
        let s_esc: String = escape(&cs(sym)).iter().collect();
        let ty_esc: String = escape(&cs(ty)).iter().collect();

        let decl_re = re_m(&format!(r"^[ \t]*{ty_esc}[ \t]*\*[ \t]*{b_esc}[ \t]*;[ \t]*\r?\n?"));
        let assign_re = re_m(&format!(
            r"^[ \t]*{b_esc}[ \t]*=[ \t]*&[ \t]*{s_esc}[ \t]*;[ \t]*\r?\n?"
        ));
        let deref_re = re(&format!(r"\([ \t]*\*[ \t]*{b_esc}[ \t]*\)|\*[ \t]*{b_esc}\b"));

        let decls = finditer(&decl_re, body, 0, body.len());
        let assigns = finditer(&assign_re, body, 0, body.len());
        if decls.len() != 1 || assigns.len() != 1 {
            return None;
        }
        let d_span = (decls[0][0].unwrap(), decls[0][1].unwrap());
        let a_span = (assigns[0][0].unwrap(), assigns[0][1].unwrap());
        skip_ranges.push(d_span);
        skip_ranges.push(a_span);
        edits.push((body_start + d_span.0, body_start + d_span.1, vec![]));
        edits.push((body_start + a_span.0, body_start + a_span.1, vec![]));

        let mut deref_spans: Vec<(usize, usize)> = Vec::new();
        for m in finditer(&deref_re, body, 0, body.len()) {
            let s = m[0].unwrap();
            let e = m[1].unwrap();
            if skip_ranges.iter().any(|&(a, b)| s >= a && e <= b) {
                continue;
            }
            deref_spans.push((s, e));
            edits.push((body_start + s, body_start + e, cs(replacement)));
            count += 1;
        }
        skip_ranges.extend(deref_spans);

        // Verify no remaining bare `__base_<sym>` uses (e.g. pointer arithmetic).
        let b_chars: Vec<char> = base_name.chars().collect();
        let bn = b_chars.len();
        let mut i = 0;
        while i + bn <= body.len() {
            if &body[i..i + bn] == b_chars.as_slice() {
                let prev_ok = i == 0 || !is_ident_char(body[i - 1]);
                let next_ok = i + bn == body.len() || !is_ident_char(body[i + bn]);
                if prev_ok && next_ok && !skip_ranges.iter().any(|&(a, b)| i >= a && i + bn <= b) {
                    return None;
                }
            }
            i += 1;
        }
    }

    // Rewrite direct uses of `sym`.
    let sym_chars: Vec<char> = sym.chars().collect();
    let sn = sym_chars.len();
    let mut i = 0;
    while i + sn <= body.len() {
        if &body[i..i + sn] == sym_chars.as_slice() {
            let prev_ok = i == 0 || !is_ident_char(body[i - 1]);
            let next_ok = i + sn == body.len() || !is_ident_char(body[i + sn]);
            if prev_ok && next_ok && !skip_ranges.iter().any(|&(a, b)| i >= a && i + sn <= b) {
                let mut p = i;
                while p > 0 && (body[p - 1] == ' ' || body[p - 1] == '\t') {
                    p -= 1;
                }
                if p > 0 && body[p - 1] == '.' {
                    i += sn;
                    continue;
                }
                if p >= 2 && body[p - 2] == '-' && body[p - 1] == '>' {
                    i += sn;
                    continue;
                }
                // Bail out if address-of `&sym` is taken.
                if p > 0 && body[p - 1] == '&' && (p == 1 || body[p - 2] != '&') {
                    return None;
                }
                // Bail out if already accessed as a struct or array.
                if i + sn < body.len() && (body[i + sn] == '.' || body[i + sn] == '[') {
                    return None;
                }
                edits.push((body_start + i, body_start + i + sn, cs(replacement)));
                count += 1;
                i += sn;
                continue;
            }
        }
        i += 1;
    }

    Some(count)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let ext_re = re_m(
        r"^([ \t]*)extern[ \t]+(u8|s8|u16|s16|u32|s32|f32)[ \t]+(D_([0-9A-Fa-f]{6,8}))[ \t]*;[ \t]*\r?\n?",
    );

    let mut decls: Vec<ExternDecl> = Vec::new();
    for m in finditer(&ext_re, source, 0, part.opening) {
        let Some(start) = m[0] else { continue };
        let Some(end) = m[1] else { continue };
        let indent: String = group(source, &m, 1).iter().collect();
        let ty: String = group(source, &m, 2).iter().collect();
        let sym: String = group(source, &m, 3).iter().collect();
        let hex: String = group(source, &m, 4).iter().collect();
        let Some(size) = scalar_size(&ty) else { continue };
        let Ok(addr) = u64::from_str_radix(&hex, 16) else { continue };
        decls.push(ExternDecl {
            start,
            end,
            indent,
            ty,
            size,
            sym,
            addr,
        });
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for i in 0..decls.len() {
        for j in 0..decls.len() {
            if i == j {
                continue;
            }
            let (d1, d2) = (&decls[i], &decls[j]);
            if d1.ty != d2.ty || d2.addr != d1.addr.wrapping_add(d1.size) {
                continue;
            }
            let struct_ty = format!("__repair_tentative_{}", d1.sym);
            let ptr_name = format!("__ptr_{}", d1.sym);
            if contains_ident(source, &struct_ty) || contains_ident(source, &ptr_name) {
                continue;
            }

            for direct in [false, true] {
                let (rep0, rep1) = if direct {
                    (format!("{}.field_0", d1.sym), format!("{}.field_1", d1.sym))
                } else {
                    (format!("{ptr_name}->field_0"), format!("{ptr_name}->field_1"))
                };
                let mut edits: Vec<Edit> = Vec::new();
                let Some(c1) = collect_symbol_edits(
                    source,
                    part.opening + 1,
                    part.end,
                    &d1.ty,
                    &d1.sym,
                    &rep0,
                    &mut edits,
                ) else {
                    continue;
                };
                let Some(c2) = collect_symbol_edits(
                    source,
                    part.opening + 1,
                    part.end,
                    &d2.ty,
                    &d2.sym,
                    &rep1,
                    &mut edits,
                ) else {
                    continue;
                };
                if c1 == 0 || c2 == 0 {
                    continue;
                }

                let new_decl = format!(
                    "{indent}typedef struct {{ {ty} field_0; {ty} field_1; }} {struct_ty};\n{indent}{struct_ty} {sym1};\n",
                    indent = d1.indent,
                    ty = d1.ty,
                    struct_ty = struct_ty,
                    sym1 = d1.sym,
                );
                edits.push((d1.start, d1.end, cs(&new_decl)));
                edits.push((d2.start, d2.end, vec![]));
                if !direct {
                    edits.push((
                        part.opening + 1,
                        part.opening + 1,
                        cs(&format!("\n    {struct_ty} *{ptr_name} = &{};", d1.sym)),
                    ));
                }

                let candidate = edit(source, &edits);
                if candidate != source {
                    let family = if direct {
                        "tentative_global_pair_direct"
                    } else {
                        "tentative_global_pair_struct"
                    };
                    let pair = (cs(family), candidate);
                    if !out.contains(&pair) {
                        out.push(pair);
                    }
                    if out.len() >= LIMIT {
                        return out;
                    }
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "tentative_global_pair_struct.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapses_adjacent_byte_externs_with_base_pointer() {
        let src: Vec<char> = "\
extern u8 D_8024E750;
extern u8 D_8024E751;

void func_8021EB98(u8 *arg0) {
    u8 *__base_D_8024E750;

    __base_D_8024E750 = &D_8024E750;

    (*__base_D_8024E750) = arg0[8];
    D_8024E751 = arg0[9];
}
"
        .chars()
        .collect();
        let out = variants(&src, &cs("func_8021EB98"));
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, cs("tentative_global_pair_struct"));
        let txt: String = out[0].1.iter().collect();
        assert!(txt.contains(
            "typedef struct { u8 field_0; u8 field_1; } __repair_tentative_D_8024E750;"
        ));
        assert!(txt.contains("__repair_tentative_D_8024E750 D_8024E750;"));
        assert!(!txt.contains("extern u8 D_8024E750;"));
        assert!(!txt.contains("extern u8 D_8024E751;"));
        assert!(!txt.contains("__base_D_8024E750"));
        assert!(txt.contains("__repair_tentative_D_8024E750 *__ptr_D_8024E750 = &D_8024E750;"));
        assert!(txt.contains("__ptr_D_8024E750->field_0 = arg0[8];"));
        assert!(txt.contains("__ptr_D_8024E750->field_1 = arg0[9];"));
    }

    #[test]
    fn collapses_direct_adjacent_externs_and_skips_non_adjacent() {
        let src: Vec<char> = "\
extern s16 D_8024E724;
extern s16 D_8024E726;
extern s16 D_8024E730;

void f(s16 a, s16 b, s16 c) {
    D_8024E724 = a;
    D_8024E726 = b;
    D_8024E730 = c;
}
"
        .chars()
        .collect();
        let out = variants(&src, &cs("f"));
        assert_eq!(out.len(), 2);
        let txt: String = out[0].1.iter().collect();
        assert!(txt.contains("__repair_tentative_D_8024E724 D_8024E724;"));
        assert!(txt.contains("__ptr_D_8024E724->field_0 = a;"));
        assert!(txt.contains("__ptr_D_8024E724->field_1 = b;"));
        assert!(txt.contains("D_8024E730 = c;"));
    }

    #[test]
    fn offers_direct_member_stores_without_pointer() {
        // An IDO 5.3 -O1 display-list setter: the target stores both bytes
        // through one `lui $at`; only the direct tentative struct gave it.
        let src: Vec<char> = "\
extern s8 D_800D0560;
extern s8 D_8011FC50;
extern s8 D_8011FC51;

void func_80070EC8(s32 arg0) {
    D_8011FC50 = 2;
    D_8011FC51 = 1;
    func_8006FC8C(1, 0);
    D_800D0560 = 0;
}
"
        .chars()
        .collect();
        let out = variants(&src, &cs("func_80070EC8"));
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].0, cs("tentative_global_pair_direct"));
        let txt: String = out[1].1.iter().collect();
        assert!(txt.contains(
            "typedef struct { s8 field_0; s8 field_1; } __repair_tentative_D_8011FC50;\n__repair_tentative_D_8011FC50 D_8011FC50;\n"
        ));
        assert!(!txt.contains("extern s8 D_8011FC51;"));
        assert!(!txt.contains("__ptr_"));
        assert!(txt.contains("    D_8011FC50.field_0 = 2;\n    D_8011FC50.field_1 = 1;\n"));
        assert!(txt.contains("extern s8 D_800D0560;"));
        assert!(txt.contains("D_800D0560 = 0;"));
        // The pointer form stays first, for the -O2 functions it was written for.
        assert_eq!(out[0].0, cs("tentative_global_pair_struct"));
        let ptr: String = out[0].1.iter().collect();
        assert!(ptr.contains("__ptr_D_8011FC50->field_1 = 1;"));
    }

    #[test]
    fn direct_form_rewrites_base_pointer_scaffolding() {
        let src: Vec<char> = "\
extern u8 D_8024E750;
extern u8 D_8024E751;

void f(u8 *arg0) {
    u8 *__base_D_8024E750;

    __base_D_8024E750 = &D_8024E750;

    (*__base_D_8024E750) = arg0[8];
    D_8024E751 = arg0[9];
}
"
        .chars()
        .collect();
        let out = variants(&src, &cs("f"));
        let txt: String = out[1].1.iter().collect();
        assert_eq!(out[1].0, cs("tentative_global_pair_direct"));
        assert!(!txt.contains("__base_D_8024E750"));
        assert!(txt.contains("D_8024E750.field_0 = arg0[8];"));
        assert!(txt.contains("D_8024E750.field_1 = arg0[9];"));
    }

    #[test]
    fn skips_when_address_taken_directly() {
        let src: Vec<char> = "\
extern u8 D_8024E750;
extern u8 D_8024E751;
void g(u8 *);

void f(u8 *arg0) {
    g(&D_8024E750);
    D_8024E750 = arg0[8];
    D_8024E751 = arg0[9];
}
"
        .chars()
        .collect();
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
