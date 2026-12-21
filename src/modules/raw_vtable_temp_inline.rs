//! Rust-only repair: inline raw-offset cfront-style vtable pointer temporaries and drop their
//! declarations in one combined child.
//!
//! ```text
//! void *vt;                                   (*(void (**)(void *, s32))
//! vt = *(void **)(arg0 + 0x1A0);                  (*(u8 **)(arg0 + 0x1A0) + 0xB4))
//! (*(void (**)(void *, s32))((u8 *)vt + 0xB4)) -> (arg0 + *(s16 *)(*(u8 **)(arg0 + 0x1A0) + 0xB0), 5);
//!     (arg0 + *(s16 *)((u8 *)vt + 0xB0), 5);
//! ```
//!
//! Also handles m2c's expanded raw-offset form (`temp_v0_2 = (*(s32 **)((s8 *)arg0 + 0x1A0));`),
//! including when a single vtable local (`void *vt;`) is reused across multiple vtable calls in the
//! same function.
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, `func_8030D354` in Aero Fighters Assault, 179 insns,
//! score 41 -> 0):
//! Hypothesis (unconfirmed in IDO source, which is proprietary): under IDO 7.1 `-O2`, every
//! declared local variable reserves a 4-byte stack home slot even when register-allocated.
//! `cfront_vtable_entry_call` only matches `M2C_FIELD(...)` syntax, so once field accesses are
//! expanded to raw pointer arithmetic (or a single `void *vt;` is reused across four vtable calls),
//! the extra local bloats the frame by 8 bytes (`-0x80` instead of `-0x78`), shifting every stack
//! slot. Inlining all vtable pointer temporaries and removing their declarations lands directly on
//! `-0x78` and score 0.

use super::aero_text::text;
use super::integer_repair_support::{address_taken, edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "raw_vtable_temp_inline";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 181,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn count_ident(clean: &[char], from: usize, to: usize, ident: &str) -> usize {
    finditer(&re(&format!(r"\b{}\b", ident)), clean, from, to).len()
}

/// Strip matching outer parentheses from a trimmed C expression.
fn strip_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (i, b) in t.bytes().enumerate() {
            match b {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 && i + 1 < t.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            s = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

/// Parse a raw-offset vtable load RHS like `*(void **)(arg0 + 0x1A0)` or
/// `(*(s32 **)((s8 *)arg0 + 0x1A0))` and return the inner address expression
/// (e.g. `arg0 + 0x1A0` or `(s8 *)arg0 + 0x1A0`) if it is side-effect-free.
fn parse_vtable_load_rhs(rhs: &str) -> Option<String> {
    let t = strip_parens(rhs);
    let after_star = t.strip_prefix('*')?.trim_start();
    if !after_star.starts_with('(') {
        return None;
    }
    let bytes = after_star.as_bytes();
    let mut depth = 0i32;
    let mut cast_end = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    cast_end = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let cast_end = cast_end?;
    let cast_ty = after_star[1..cast_end].trim();
    // Must be a pointer-to-pointer cast like `void **`, `s32 **`, `u8 **`, `s8 **`, `M2C_UNK **`.
    if !cast_ty.ends_with("**") {
        return None;
    }
    let addr_raw = after_star[cast_end + 1..].trim();
    if !addr_raw.starts_with('(') || !addr_raw.ends_with(')') {
        return None;
    }
    let addr = strip_parens(addr_raw);
    if addr.is_empty()
        || !addr.contains('+')
        || addr.contains('=')
        || addr.contains("++")
        || addr.contains("--")
        || addr.contains(',')
        || addr.contains(';')
    {
        return None;
    }
    Some(addr.to_string())
}

fn line_ranges(s: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, b) in s.bytes().enumerate() {
        if b == b'\n' {
            out.push((start, i + 1));
            start = i + 1;
        }
    }
    if start < s.len() {
        out.push((start, s.len()));
    }
    out
}

/// Check if a line between a vtable load and its vtable call is safe to cross
/// (simple non-call, non-branch statement that doesn't touch the vtable offset or `var`).
fn safe_intervening_line(line: &str, var: &str, base_expr: &str) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return true;
    }
    for kw in ["if", "else", "switch", "case", "default", "for", "while", "do", "goto", "return", "break", "continue"] {
        if t.starts_with(kw) && t[kw.len()..].chars().next().is_some_and(|c| !c.is_ascii_alphanumeric() && c != '_') {
            return false;
        }
    }
    if t.contains('{') || t.contains('}') {
        return false;
    }
    // Reject function calls (an identifier immediately followed by `(`) except simple casts.
    let bytes = t.as_bytes();
    for i in 1..bytes.len() {
        if bytes[i] == b'(' && is_ident(bytes[i - 1]) {
            return false;
        }
    }
    // Must not mention `var` or the vtable offset expression.
    if contains_word(t, var) || t.contains(base_expr) {
        return false;
    }
    true
}

fn contains_word(haystack: &str, word: &str) -> bool {
    let b = haystack.as_bytes();
    let mut from = 0;
    while let Some(p) = haystack[from..].find(word) {
        let at = from + p;
        let end = at + word.len();
        if (at == 0 || !is_ident(b[at - 1])) && (end == b.len() || !is_ident(b[end])) {
            return true;
        }
        from = end;
    }
    false
}

/// Rewrite one raw-offset vtable pointer local (single-use or reused across multiple vtable calls)
/// inside `cur`, returning `Some(next)` if eliminated.
fn inline_one_vtable_local(src: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(src, name)?;
    let clean = &part.clean;
    let decl_re = re(r"[ \t]*(?:void|u8|s8|char|s32|u32|M2C_UNK)\s*\*\s*([A-Za-z_]\w*)\s*;[ \t]*\n");
    for d in finditer(&decl_re, clean, part.opening, part.end) {
        let var = text(clean, d[2].unwrap(), d[3].unwrap());
        if address_taken(&clean[part.opening..part.end], &cs(&var)) {
            continue;
        }
        let body_start = d[1].unwrap();
        let body_str: String = src[body_start..part.end].iter().collect();
        let lines = line_ranges(&body_str);

        let assign_prefix = format!("{var} = ");
        let mut pairs: Vec<(usize, usize, String)> = Vec::new();
        let mut used_lines: Vec<bool> = vec![false; lines.len()];
        let mut ok = true;

        let mut i = 0;
        while i < lines.len() {
            let (ls, le) = lines[i];
            let line = &body_str[ls..le];
            let trimmed = line.trim();
            if !contains_word(trimmed, &var) {
                i += 1;
                continue;
            }
            // Must be an assignment `var = <vtable_load>;`.
            let Some(rest) = trimmed.strip_prefix(&assign_prefix) else {
                ok = false;
                break;
            };
            let Some(rhs) = rest.strip_suffix(';') else {
                ok = false;
                break;
            };
            let Some(addr_expr) = parse_vtable_load_rhs(rhs) else {
                ok = false;
                break;
            };
            // Find the paired vtable call within the next few lines.
            let mut found_call = None;
            for j in (i + 1)..lines.len().min(i + 6) {
                let (cs_off, ce_off) = lines[j];
                let cline = &body_str[cs_off..ce_off];
                if contains_word(cline, &var) {
                    found_call = Some(j);
                    break;
                }
                if !safe_intervening_line(cline, &var, &addr_expr) {
                    break;
                }
            }
            let Some(call_idx) = found_call else {
                ok = false;
                break;
            };
            let (cs_off, ce_off) = lines[call_idx];
            let call_line = &body_str[cs_off..ce_off];
            // The call line must reference `var` twice as `(u8 *)var` or `(s8 *)var`,
            // once for a function pointer deref (`(**)` or `(*)` casting a `**)` load)
            // and once for an `s16 *` this-adjustment.
            let has_fn_ptr_call = call_line.contains("(**)")
                || (call_line.contains("(*)") && call_line.contains("**)"));
            if !has_fn_ptr_call || !call_line.contains("s16 *") {
                ok = false;
                break;
            }
            let byte_cast_u8 = format!("(u8 *){var}");
            let byte_cast_s8 = format!("(s8 *){var}");
            let (pat, repl) = if call_line.matches(&byte_cast_u8).count() == 2 {
                (byte_cast_u8, format!("*(u8 **)({addr_expr})"))
            } else if call_line.matches(&byte_cast_s8).count() == 2 {
                (byte_cast_s8, format!("*(s8 **)({addr_expr})"))
            } else {
                ok = false;
                break;
            };
            let new_call = call_line.replacen(&pat, &repl, 2);
            if contains_word(&new_call, &var) {
                ok = false;
                break;
            }
            used_lines[i] = true;
            used_lines[call_idx] = true;
            pairs.push((ls, le, String::new()));
            pairs.push((cs_off, ce_off, new_call));
            i = call_idx + 1;
        }

        if !ok || pairs.is_empty() {
            continue;
        }
        // Double-check no mentions of `var` remain before the declaration or anywhere else.
        let total_mentions = count_ident(clean, part.opening, part.end, &var);
        // 1 in declaration + 1 per load assignment + 2 per vtable call = 1 + 3 * (pairs.len() / 2)
        if total_mentions != 1 + 3 * (pairs.len() / 2) {
            continue;
        }
        let mut edits: Vec<(usize, usize, Vec<char>)> = Vec::new();
        edits.push((d[0].unwrap(), d[1].unwrap(), vec![]));
        for (bs, be, repl) in pairs {
            // Convert byte offsets in `body_str` to char offsets in `src`.
            let c_start = body_start + body_str[..bs].chars().count();
            let c_end = body_start + body_str[..be].chars().count();
            edits.push((c_start, c_end, cs(&repl)));
        }
        return Some(edit(src, &edits));
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut cur = source.to_vec();
    let mut changed = false;
    for _ in 0..16 {
        match inline_one_vtable_local(&cur, name) {
            Some(next) => {
                cur = next;
                changed = true;
            }
            None => break,
        }
    }
    if !changed {
        return vec![];
    }
    vec![(cs(FAMILY), cur)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "raw_vtable_temp_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str, fn_name: &str) -> Vec<String> {
        variants(&cs(src), &cs(fn_name))
            .into_iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn inlines_reused_vtable_local_across_multiple_calls() {
        let src = "\
void f(u8 *arg0, s32 arg1) {
    void *vt;

    vt = *(void **)(arg0 + 0x1A0);
    (*(void (**)(void *, s32))((u8 *)vt + 0xB4))(arg0 + *(s16 *)((u8 *)vt + 0xB0), 5);
    vt = *(void **)(arg0 + 0x27C);
    (*(void (**)(void *))((u8 *)vt + 0x1C))(arg0 + 0x1A4 + *(s16 *)((u8 *)vt + 0x18));
}
";
        let out = texts(src, "f");
        assert_eq!(out.len(), 1, "{out:?}");
        let t = &out[0];
        assert!(!t.contains("void *vt;"), "{t}");
        assert!(
            t.contains("(*(void (**)(void *, s32))(*(u8 **)(arg0 + 0x1A0) + 0xB4))(arg0 + *(s16 *)(*(u8 **)(arg0 + 0x1A0) + 0xB0), 5);"),
            "{t}"
        );
        assert!(
            t.contains("(*(void (**)(void *))(*(u8 **)(arg0 + 0x27C) + 0x1C))(arg0 + 0x1A4 + *(s16 *)(*(u8 **)(arg0 + 0x27C) + 0x18));"),
            "{t}"
        );
    }

    #[test]
    fn inlines_m2c_expanded_vtable_temps_with_intervening_stores() {
        let src = "\
void f(u8 *arg0) {
    void *temp_v0_2;
    void *temp_v0_3;
    void *temp_v1;

    temp_v0_2 = (*(s32 **)((s8 *)arg0 + 0x1A0));
    (*(s32 (**)(void *, s32))((s8 *)temp_v0_2 + 0xB4))((*(s16 *)((s8 *)temp_v0_2 + 0xB0)) + arg0, 5);
    temp_v0_3 = (*(s32 **)((s8 *)arg0 + 0x27C));
    temp_v1 = arg0 + 0x1A4;
    (*(s32 **)((s8 *)arg0 + 0xC)) = temp_v1;
    (*(void (**)(void *))((s8 *)temp_v0_3 + 0x1C))((*(s16 *)((s8 *)temp_v0_3 + 0x18)) + arg0 + 0x1A4);
}
";
        let out = texts(src, "f");
        assert_eq!(out.len(), 1, "{out:?}");
        let t = &out[0];
        assert!(!t.contains("temp_v0_2") && !t.contains("temp_v0_3"), "{t}");
        assert!(t.contains("void *temp_v1;"), "{t}");
        assert!(
            t.contains("(*(s32 (**)(void *, s32))(*(s8 **)((s8 *)arg0 + 0x1A0) + 0xB4))((*(s16 *)(*(s8 **)((s8 *)arg0 + 0x1A0) + 0xB0)) + arg0, 5);"),
            "{t}"
        );
    }

    #[test]
    fn inlines_cast_function_pointer_vtable_calls() {
        let src = "\
void func_8029E704(u8 *arg0) {
    void *tmp;
    void *tmp2;

    tmp = *(void **)(arg0 + 0x1B4);
    *(f32 *)(arg0 + 0x58) = *(f32 *)(arg0 + 0x304) + *(f32 *)(arg0 + 0x2F8);
    ((void (*)(u8 *, f32))(*(s32 **)((u8 *)tmp + 0x1C)))(arg0 + *(s16 *)((u8 *)tmp + 0x18) + 0x104, 0.0f);
    tmp2 = *(void **)(arg0 + 0x2A4);
    ((void (*)(u8 *, f32))(*(s32 **)((u8 *)tmp2 + 0x1C)))(arg0 + *(s16 *)((u8 *)tmp2 + 0x18) + 0x1F4, 0.0f);
    tmp2 = *(void **)(arg0 + 0x2A4);
    ((void (*)(u8 *, s32, f32))(*(s32 **)((u8 *)tmp2 + 0x24)))(arg0 + *(s16 *)((u8 *)tmp2 + 0x20) + 0x1F4, 3, (f32)1.0);
}
";
        let out = texts(src, "func_8029E704");
        assert_eq!(out.len(), 1, "{out:?}");
        let t = &out[0];
        assert!(!t.contains("void *tmp;") && !t.contains("void *tmp2;"), "{t}");
        assert!(
            t.contains("((void (*)(u8 *, f32))(*(s32 **)(*(u8 **)(arg0 + 0x1B4) + 0x1C)))(arg0 + *(s16 *)(*(u8 **)(arg0 + 0x1B4) + 0x18) + 0x104, 0.0f);"),
            "{t}"
        );
        assert!(
            t.contains("((void (*)(u8 *, s32, f32))(*(s32 **)(*(u8 **)(arg0 + 0x2A4) + 0x24)))(arg0 + *(s16 *)(*(u8 **)(arg0 + 0x2A4) + 0x20) + 0x1F4, 3, (f32)1.0);"),
            "{t}"
        );
    }

    #[test]
    fn skips_local_with_non_vtable_use() {
        let src = "\
void f(u8 *arg0) {
    void *vt;
    vt = *(void **)(arg0 + 0x1A0);
    (*(void (**)(void *))((u8 *)vt + 0x1C))(arg0 + *(s16 *)((u8 *)vt + 0x18));
    *(void **)(arg0 + 8) = vt;
}
";
        assert!(texts(src, "f").is_empty());
    }
}
