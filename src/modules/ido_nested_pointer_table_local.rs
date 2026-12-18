//! Rust-only repair: inline a single-use index local into a nested pointer-table dereference
//! through typed outer/inner structs, splitting the outer pointer load into a named local in the
//! index local's declaration slot, and optionally pairing with `discarded_result_void`.
//!
//! Under IDO 7.1 `-O2` (observed on N64 `_aobj.c` `func_8020321C`, 130 -> 10 -> 0):
//! m2c emits:
//! ```c
//! s32 temp_v;
//! s32 temp_a3;
//! ...
//! temp_v = *(u8 *)(base2 + off_idx);
//! temp_a3 = *(s32 *)(*(s8 **)(table + temp_v * 4 + 0xC) + 0x10);
//! ```
//! With raw byte-pointer arithmetic and a separate `temp_v` local, IDO puts the shifted index first
//! in `addu` and assigns a different temporary register rotation for the rest of the function.
//! Inlining `temp_v` into a typed struct array (`table->entries[idx]`) fixes the `addu` operand
//! order (`base` first, `idx << 2` second) and frees the index temp, while splitting the
//! intermediate pointer dereference into a named local (`entry = table->entries[idx]; dst =
//! entry->field;`) declared in `temp_v`'s slot preserves IDO's stack frame layout and allocates
//! `entry` to `$v0`/`$v1` instead of `$t2` (130 -> 10). Pairing with `discarded_result_void`
//! (declaring a preceding discarded-result `s32` callee as `void`) lets IDO allocate `entry` to
//! `$v0` instead of `$v1` (10 -> 0).
use super::csource::{blank, find};
use super::discarded_result_void;
use super::pattern_repairs::{group, re};
use super::{cs, escape, RustRepairMeta};

const FAMILY: &str = "ido_nested_pointer_table_local";
const FAMILY_VOID: &str = "ido_nested_pointer_table_local_void";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, FAMILY_VOID],
    needs: &["source", "name", "header"],
    order: 1003,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn to_string(chars: &[char]) -> String {
    chars.iter().collect()
}

fn regex_escape(s: &str) -> String {
    to_string(&escape(&cs(s)))
}

fn balanced(t: &str) -> bool {
    let mut depth = 0i32;
    for ch in t.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn unwrap_parens(t: &str) -> &str {
    let mut s = t.trim();
    while s.starts_with('(') && s.ends_with(')') && balanced(&s[1..s.len() - 1]) {
        s = s[1..s.len() - 1].trim();
    }
    s
}

fn split_top_plus(t: &str) -> Vec<String> {
    let s = unwrap_parens(t);
    let b = s.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut last = 0usize;
    for i in 0..b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'+' if depth == 0 => {
                let prev = i.checked_sub(1).and_then(|j| b.get(j)).copied();
                let next = b.get(i + 1).copied();
                if prev != Some(b'+') && next != Some(b'+') && next != Some(b'=') {
                    parts.push(s[last..i].trim().to_string());
                    last = i + 1;
                }
            }
            _ => {}
        }
    }
    parts.push(s[last..].trim().to_string());
    if parts.len() > 1 {
        let mut flat = Vec::new();
        for p in parts {
            let sub = unwrap_parens(&p);
            if sub.len() < p.len() {
                flat.extend(split_top_plus(sub));
            } else {
                flat.push(p);
            }
        }
        return flat;
    }
    parts
}

fn parse_uint(raw: &str) -> Option<u32> {
    let s = unwrap_parens(raw).trim_end_matches(['u', 'U']);
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) {
        s.parse::<u32>().ok()
    } else {
        None
    }
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn strip_int_cast(raw: &str) -> &str {
    let s = unwrap_parens(raw);
    if let Some(rest) = s.strip_prefix('(') {
        if let Some(close) = rest.find(')') {
            let ty = rest[..close].trim();
            if matches!(ty, "s32" | "u32" | "int" | "unsigned int" | "s16" | "u16" | "s8" | "u8") {
                return unwrap_parens(&rest[close + 1..]);
            }
        }
    }
    s
}

/// Checks if `term` is `idx_var * 4`, `4 * idx_var`, or `idx_var << 2` (with optional parens/casts).
fn is_scaled_by_4(term: &str, idx_var: &str) -> bool {
    let s = unwrap_parens(term);
    if let Some((lhs, rhs)) = s.split_once("<<") {
        return strip_int_cast(lhs) == idx_var && parse_uint(rhs) == Some(2);
    }
    if let Some((lhs, rhs)) = s.split_once('*') {
        let l = strip_int_cast(lhs);
        let r = strip_int_cast(rhs);
        return (l == idx_var && parse_uint(r) == Some(4))
            || (r == idx_var && parse_uint(l) == Some(4));
    }
    false
}

fn count_ident_occurrences(text: &str, ident: &str) -> usize {
    let pat = re(&format!(r"\b{}\b", regex_escape(ident)));
    pat.find_all(&cs(text)).len()
}

fn pick_fresh_name(base: &str, src: &str, header: &str) -> String {
    if count_ident_occurrences(src, base) == 0 && count_ident_occurrences(header, base) == 0 {
        return base.to_string();
    }
    for k in 1..100 {
        let cand = format!("{base}_{k}");
        if count_ident_occurrences(src, &cand) == 0 && count_ident_occurrences(header, &cand) == 0 {
            return cand;
        }
    }
    format!("{base}_uniq")
}

/// Parse `*(val_type *)(*(mid_type *)(inner_sum) + off2)` or `*(val_type *)(*(mid_type *)(inner_sum))`.
/// Returns `(val_type, inner_sum, off2)`.
fn parse_nested_deref(expr: &str) -> Option<(String, String, u32)> {
    let s = unwrap_parens(expr);
    let rest = s.strip_prefix('*')?.trim_start();
    let rest = rest.strip_prefix('(')?;
    let close_ty = rest.find(')')?;
    let val_ptr_ty = rest[..close_ty].trim();
    let val_ty = val_ptr_ty.strip_suffix('*')?.trim();
    if val_ty.is_empty() {
        return None;
    }
    let after_ty = rest[close_ty + 1..].trim();
    if !after_ty.starts_with('(') || !after_ty.ends_with(')') || !balanced(&after_ty[1..after_ty.len() - 1]) {
        return None;
    }
    let outer_inner = &after_ty[1..after_ty.len() - 1];
    let outer_parts = split_top_plus(outer_inner);
    let (mid_expr, off2) = match outer_parts.as_slice() {
        [only] => (only.as_str(), 0u32),
        [a, b] => {
            if let Some(o) = parse_uint(b) {
                (a.as_str(), o)
            } else if let Some(o) = parse_uint(a) {
                (b.as_str(), o)
            } else {
                return None;
            }
        }
        _ => return None,
    };

    // Parse mid_expr = *(mid_ptr_type *)(inner_sum)
    let ms = unwrap_parens(mid_expr);
    let mrest = ms.strip_prefix('*')?.trim_start();
    let mrest = mrest.strip_prefix('(')?;
    let mclose = mrest.find(')')?;
    let mid_ptr_ty = mrest[..mclose].trim();
    if !mid_ptr_ty.ends_with("**") && !mid_ptr_ty.ends_with("* *") {
        return None;
    }
    let mafter = mrest[mclose + 1..].trim();
    if !mafter.starts_with('(') || !mafter.ends_with(')') || !balanced(&mafter[1..mafter.len() - 1]) {
        return None;
    }
    let inner_sum = mafter[1..mafter.len() - 1].trim().to_string();
    Some((val_ty.to_string(), inner_sum, off2))
}

/// Parse `inner_sum` into `(base_ident, off1)` given `idx_var`.
fn parse_table_sum(inner_sum: &str, idx_var: &str) -> Option<(String, u32)> {
    let parts = split_top_plus(inner_sum);
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let mut base: Option<String> = None;
    let mut saw_idx = false;
    let mut off1 = 0u32;
    let mut saw_off = false;
    for part in &parts {
        if !saw_idx && is_scaled_by_4(part, idx_var) {
            saw_idx = true;
        } else if !saw_off && parse_uint(part).is_some() {
            off1 = parse_uint(part)?;
            saw_off = true;
        } else {
            let clean = unwrap_parens(part);
            if base.is_none() && is_ident(clean) {
                base = Some(clean.to_string());
            } else {
                return None;
            }
        }
    }
    if saw_idx {
        base.map(|b| (b, off1))
    } else {
        None
    }
}

fn build_typedefs(inner_ty: &str, outer_ty: &str, val_ty: &str, off1: u32, off2: u32) -> String {
    let mut out = String::new();
    out.push_str("typedef struct {\n");
    if off2 > 0 {
        out.push_str(&format!("    u8 pad_0[0x{off2:X}];\n"));
    }
    if val_ty.ends_with('*') {
        out.push_str(&format!("    {val_ty}field;\n"));
    } else {
        out.push_str(&format!("    {val_ty} field;\n"));
    }
    out.push_str(&format!("}} {inner_ty};\n\n"));

    out.push_str("typedef struct {\n");
    if off1 > 0 {
        out.push_str(&format!("    u8 pad_0[0x{off1:X}];\n"));
    }
    out.push_str(&format!("    {inner_ty} *entries[1];\n"));
    out.push_str(&format!("}} {outer_ty};\n\n"));
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else {
        return vec![];
    };
    let clean = blank(source);
    let src_str = to_string(source);
    let clean_str = to_string(&clean);
    let header_str = to_string(header);

    let func_start_char = span.0;
    let func_end_char = span.1.min(source.len());
    let Some(brace_char) = (func_start_char..func_end_char).find(|&i| clean[i] == '{') else {
        return vec![];
    };

    let func_start_byte: usize = source[..func_start_char].iter().map(|c| c.len_utf8()).sum();
    let brace_byte: usize = source[..brace_char].iter().map(|c| c.len_utf8()).sum();
    let func_end_byte: usize = source[..func_end_char].iter().map(|c| c.len_utf8()).sum();

    let prelude = &src_str[..func_start_byte];
    // The blanked text has the source's characters, not its bytes (a multi-byte character in a comment or string is
    // one space there): slice it by characters. Slicing it at the source's byte offsets panicked (an error report).
    let prelude_clean = &to_string(&clean[..func_start_char]);
    let body = &src_str[brace_byte..func_end_byte];
    let body_clean = &to_string(&clean[brace_char..func_end_char]);

    // Match two consecutive assignment statements:
    //   <indent><idx_var> = <idx_expr>;
    //   <indent><dst> = <rhs>;
    let pair_re = re(
        r"(?m)^([ \t]*)([A-Za-z_]\w*)[ \t]*=[ \t]*([^;\n]+);[ \t]*\n[ \t]*([A-Za-z_]\w*)[ \t]*=[ \t]*([^;\n]+);",
    );

    let mut out: Vec<(Text, Text)> = Vec::new();
    let body_chars = cs(body);

    for m in pair_re.find_all(&body_chars) {
        let indent = to_string(group(&body_chars, &m, 1));
        let idx_var = to_string(group(&body_chars, &m, 2));
        let idx_expr = to_string(group(&body_chars, &m, 3)).trim().to_string();
        let dst = to_string(group(&body_chars, &m, 4));
        let rhs = to_string(group(&body_chars, &m, 5)).trim().to_string();

        if idx_var == dst {
            continue;
        }
        let Some((val_ty, inner_sum, off2)) = parse_nested_deref(&rhs) else {
            continue;
        };
        let Some((base, off1)) = parse_table_sum(&inner_sum, &idx_var) else {
            continue;
        };

        // idx_var must be a local variable declared in body and used only at decl + assign + table index (3 times total).
        if count_ident_occurrences(body_clean, &idx_var) != 3 {
            continue;
        }
        let decl_re = re(&format!(
            r"(?m)^([ \t]*)(?:s32|u32|s16|u16|s8|u8|int|unsigned[ \t]+int)[ \t]+{}\s*;",
            regex_escape(&idx_var)
        ));
        let Some(decl_m) = decl_re.search(&body_chars, 0) else {
            continue;
        };

        let inner_ty = pick_fresh_name(&format!("TableEntry_{base}"), &src_str, &header_str);
        let outer_ty = pick_fresh_name(&format!("TableBank_{base}"), &src_str, &header_str);
        let entry_var = pick_fresh_name(&format!("entry_{idx_var}"), &src_str, &header_str);

        let typedefs = build_typedefs(&inner_ty, &outer_ty, &val_ty, off1, off2);

        // Check if `base` is an extern byte/void pointer declared in prelude and only used once in body.
        let extern_re = re(&format!(
            r"(?m)^([ \t]*extern[ \t]+)(?:s8|u8|char|void)[ \t]*\*[ \t]*({})\s*;",
            regex_escape(&base)
        ));
        let prelude_chars = cs(prelude_clean);
        let can_retype_extern = count_ident_occurrences(body_clean, &base) == 1
            && count_ident_occurrences(&header_str, &base) == 0
            && extern_re.search(&prelude_chars, 0).is_some();

        let base_access = if can_retype_extern {
            format!("{base}->entries[{idx_expr}]")
        } else {
            format!("(({outer_ty} *){base})->entries[{idx_expr}]")
        };

        // Rebuild body: replace decl and pair.
        let decl_s = decl_m[0].unwrap();
        let decl_e = decl_m[1].unwrap();
        let decl_indent = to_string(group(&body_chars, &decl_m, 1));
        let pair_s = m[0].unwrap();
        let pair_e = m[1].unwrap();
        if decl_e > pair_s {
            continue;
        }

        let new_decl = format!("{decl_indent}{inner_ty} *{entry_var};");
        let new_pair = format!(
            "{indent}{entry_var} = {base_access};\n{indent}{dst} = {entry_var}->field;"
        );

        let mut new_body = String::new();
        new_body.push_str(&to_string(&body_chars[..decl_s]));
        new_body.push_str(&new_decl);
        new_body.push_str(&to_string(&body_chars[decl_e..pair_s]));
        new_body.push_str(&new_pair);
        new_body.push_str(&to_string(&body_chars[pair_e..]));

        // Rebuild prelude with typedefs (and retyped extern if applicable).
        let new_prelude = if can_retype_extern {
            let em = extern_re.search(&prelude_chars, 0).unwrap();
            let es = em[0].unwrap();
            let ee = em[1].unwrap();
            let prefix = to_string(group(&prelude_chars, &em, 1));
            let orig_prelude_chars = cs(prelude);
            let mut p = String::new();
            p.push_str(&to_string(&orig_prelude_chars[..es]));
            p.push_str(&typedefs);
            p.push_str(&format!("{prefix}{outer_ty} *{base};"));
            p.push_str(&to_string(&orig_prelude_chars[ee..]));
            p
        } else {
            format!("{prelude}{typedefs}")
        };

        let mut child_str = String::new();
        child_str.push_str(&new_prelude);
        child_str.push_str(&src_str[func_start_byte..brace_byte]);
        child_str.push_str(&new_body);
        child_str.push_str(&src_str[func_end_byte..]);

        let child_chars = cs(&child_str);
        out.push((cs(FAMILY), child_chars.clone()));

        // Also offer combined variant with discarded_result_void (all discarded callees -> void).
        let void_kids = discarded_result_void::variants(&child_chars, name, header);
        if let Some((_, combined)) = void_kids.last() {
            if combined != &child_chars {
                out.push((cs(FAMILY_VOID), combined.clone()));
            }
        }
        break;
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_nested_pointer_table_local.variants" => {
            let header = a.get(2).map(|h| text(h)).unwrap_or_default();
            let v = variants(&text(a[0]), &text(a[1]), &header);
            Some(list(&v, |(f, x)| tuple(&[s(f), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"s16 alSndpAllocate(void *, s32);
s32 alSndpDeallocate(void *, s16);
s32 alSndpGetState(void *);
extern s8 *gSfxPlayer;
extern s8 *gEmitterPool;
extern s8 *gSfxAlBank;
extern s16 *gSfxSndHandles;

void func_test(u8 arg0) {
    s32 temp_v;
    s32 temp_a3;
    s32 temp_s0;

    temp_s0 = arg0 * 0xB4;
    if (alSndpGetState(gSfxPlayer) != 0) {
        return;
    }
    alSndpDeallocate(gSfxPlayer, gSfxSndHandles[*(u8 *)(gEmitterPool + temp_s0 + 0xAD)]);
    temp_v = *(u8 *)(gEmitterPool + temp_s0 + 0x8C);
    temp_a3 = *(s32 *)(*(s8 **)(gSfxAlBank + temp_v * 4 + 0xC) + 0x10);
    gSfxSndHandles[*(u8 *)(gEmitterPool + temp_s0 + 0xAD)] = alSndpAllocate(gSfxPlayer, temp_a3);
}
"#;

    #[test]
    fn rewrites_nested_pointer_table_and_pairs_void_callee() {
        let out = variants(&cs(SAMPLE), &cs("func_test"), &[]);
        assert_eq!(out.len(), 2);
        assert_eq!(to_string(&out[0].0), FAMILY);
        assert_eq!(to_string(&out[1].0), FAMILY_VOID);

        let c0 = to_string(&out[0].1);
        assert!(c0.contains("typedef struct {\n    u8 pad_0[0x10];\n    s32 field;\n} TableEntry_gSfxAlBank;"), "{c0}");
        assert!(c0.contains("typedef struct {\n    u8 pad_0[0xC];\n    TableEntry_gSfxAlBank *entries[1];\n} TableBank_gSfxAlBank;"), "{c0}");
        assert!(c0.contains("extern TableBank_gSfxAlBank *gSfxAlBank;"), "{c0}");
        assert!(c0.contains("TableEntry_gSfxAlBank *entry_temp_v;"), "{c0}");
        assert!(c0.contains("entry_temp_v = gSfxAlBank->entries[*(u8 *)(gEmitterPool + temp_s0 + 0x8C)];"), "{c0}");
        assert!(c0.contains("temp_a3 = entry_temp_v->field;"), "{c0}");
        assert!(c0.contains("s32 alSndpDeallocate(void *, s16);"), "{c0}");

        let c1 = to_string(&out[1].1);
        assert!(c1.contains("void alSndpDeallocate(void *, s16);"), "{c1}");
        assert!(c1.contains("s32 alSndpGetState(void *);"), "{c1}");
    }

    #[test]
    fn multibyte_characters_in_comments_are_not_a_panic() {
        let commented = SAMPLE.replace("extern s8 *gSfxPlayer;", "extern s8 *gSfxPlayer; /* caf\u{e9} \u{2014} \u{1f600} */")
            .replace("    s32 temp_v;", "    s32 temp_v; // na\u{ef}ve \u{2014} \u{1f600}");
        let out = variants(&cs(&commented), &cs("func_test"), &[]);
        assert_eq!(out.len(), 2);
        assert!(to_string(&out[0].1).contains("temp_a3 = entry_temp_v->field;"));
        assert!(to_string(&out[0].1).contains("\u{1f600}"));
    }

    #[test]
    fn skips_when_index_local_is_reused() {
        let reused = SAMPLE.replace(
            "gSfxSndHandles[*(u8 *)(gEmitterPool + temp_s0 + 0xAD)] = alSndpAllocate(gSfxPlayer, temp_a3);",
            "gSfxSndHandles[temp_v] = alSndpAllocate(gSfxPlayer, temp_a3);",
        );
        assert!(variants(&cs(&reused), &cs("func_test"), &[]).is_empty());
    }
}
