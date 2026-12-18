//! Rust-only repair: recover IDO 7.1 `-O2` `andi $v0, $zero, 0xff` read-backs of a just-stored
//! `u8` zero field and shrink the inflated m2c stack frame in one combined child.
//!
//! ```text
//! s32 f(u8 *arg0, s32 arg1) {              s32 f(u8 *arg0, s32 arg1) {
//!     f32 *sp30;                               f32 *sp30;
//!     f32 *temp_a0;
//!     s16 temp_a2, temp_v0, temp_v1;
//!     s32 temp_v0_2;
//!     temp_v0 = 0 & 0xFF;
//!     temp_v1 = temp_v0 - 1;
//!     temp_a2 = temp_v0 + 1;
//!     M2C_FIELD(arg0, u16 *, 4) = 1;           M2C_FIELD(arg0, s16 *, 4) = 1;
//!     M2C_FIELD(arg0, u8 *, 0xA4) = 0U;   ->   M2C_FIELD(arg0, u8 *, 0xA4) = 0U;
//!     M2C_FIELD(arg0, s16 *, 0xA6) = temp_v1;  M2C_FIELD(arg0, s16 *, 0xA6) = M2C_FIELD(arg0, u8 *, 0xA4) - 1;
//!     M2C_FIELD(arg0, s16 *, 0xA8) = temp_v0;  M2C_FIELD(arg0, s16 *, 0xA8) = M2C_FIELD(arg0, u8 *, 0xA4);
//!     M2C_FIELD(arg0, s16 *, 0xAA) = temp_a2;  M2C_FIELD(arg0, s16 *, 0xAA) = M2C_FIELD(arg0, u8 *, 0xA4) + 1;
//!     M2C_FIELD(arg0, s16 *, 0x160) = 1;       M2C_FIELD(arg0, s16 *, 0x160) = 1;
//!     temp_v0_2 = g();                         M2C_FIELD(arg0, s32 *, 0xC) = g();
//!     M2C_FIELD(arg0, s32 *, 0xC) = temp_v0_2; h(M2C_FIELD(arg0, s32 *, 0xC));
//!     h(temp_v0_2);
//!     temp_a0 = arg0 + 0x24;                   sp30 = (f32 *)(arg0 + 0x24);
//!     sp30 = temp_a0;
//!     use(temp_a0);                            use(sp30);
//! }                                        }
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, `func_802FBF74` in Aero Fighters Assault, 200 insns,
//! score 167 -> 0):
//! Hypothesis (unconfirmed in IDO source, which is proprietary):
//! 1. Under IDO 7.1 `-O2`, storing `0` to a `u8` struct field and immediately reading that field
//!    back (`s->fA6 = s->fA4 - 1; s->fA8 = s->fA4; s->fAA = s->fA4 + 1;`) causes IDO's CSE/copy
//!    propagation to forward the zero through the `u8` mask as `andi $v0, $zero, 0xff`, followed
//!    by `addiu $v1, $v0, -1` and `addiu $a2, $v0, 1`. m2c lowers that to `temp_v0 = 0 & 0xFF;`,
//!    which IDO constant-folds away.
//! 2. Every declared scalar local in IDO `-O2` reserves a 4-byte stack home slot, so m2c's
//!    redundant call-result locals (`temp_v0_2`..`temp_v0_7`) and pointer aliases (`temp_a0`,
//!    `temp_a0_2` copied into `sp30`) inflate the frame (`-0x60` vs `-0x38`).
//! 3. Mixing `u16 *` and `s16 *` for constant-1 stores prevents IDO from sharing a single
//!    `addiu $a3, $zero, 1` register.
//! Combining the `u8` zero read-back, halfword signedness unification, call-result inlining,
//! and pointer-alias collapse in one child reaches score 0 directly from the m2c saved best.

use std::collections::HashSet;

use super::aero_text::text;
use super::integer_repair_support::{address_taken, edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_zero_byte_readback_frame";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn count_ident(clean: &[char], from: usize, to: usize, ident: &str) -> usize {
    finditer(&re(&format!(r"\b{}\b", ident)), clean, from, to).len()
}

/// Remove a local declaration line for `var` inside `[opening, end)`.
fn find_local_decl(clean: &[char], opening: usize, end: usize, var: &str) -> Option<(usize, usize)> {
    let decl_re = re(&format!(
        r"[ \t]*[A-Za-z_][\w \t]*\*?[ \t]*{v}\s*;[ \t]*\n",
        v = var
    ));
    finditer(&decl_re, clean, opening, end)
        .first()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
}

/// Unwrap simple `do { ... } while (0);` fences inside the function body.
fn unwrap_do_while_fences(src: &[char], name: &[char]) -> Vec<char> {
    let mut cur = src.to_vec();
    for _ in 0..8 {
        let Some(part) = view(&cur, name) else { break };
        let pat = re(r"([ \t]*)do\s*\{([^{}]*)\}\s*while\s*\(\s*0\s*\)\s*;");
        let matches = finditer(&pat, &part.clean, part.opening, part.end);
        if matches.is_empty() {
            break;
        }
        let edits: Vec<_> = matches
            .iter()
            .map(|m| {
                let indent = text(&cur, m[2].unwrap(), m[3].unwrap());
                let inner = text(&cur, m[4].unwrap(), m[5].unwrap()).trim().to_string();
                let repl = format!("{indent}{inner}");
                (m[0].unwrap(), m[1].unwrap(), cs(&repl))
            })
            .collect();
        cur = edit(&cur, &edits);
    }
    cur
}

/// Replace `z = 0 & 0xFF;` and derived `d = z +/- K;` temps with read-backs of the first
/// `M2C_FIELD(base, u8 *, off) = 0U;` (or `= 0;`) store in the function.
fn replace_zero_byte_readback(src: &[char], name: &[char]) -> Option<(Vec<char>, String)> {
    let part = view(src, name)?;
    let clean = &part.clean;

    // 1. Find `zvar = 0 & 0xFF;` (or `0 & 0xff`).
    let zero_re = re(r"[ \t]*([A-Za-z_]\w*)\s*=\s*0\s*&\s*0[xX][fF][fF]\s*;[ \t]*\n");
    let zm = finditer(&zero_re, clean, part.opening, part.end)
        .first()?
        .clone();
    let zvar = text(clean, zm[2].unwrap(), zm[3].unwrap());
    if address_taken(&clean[part.opening..part.end], &cs(&zvar)) {
        return None;
    }

    // 2. Find the first `M2C_FIELD(base, u8 *, off) = 0U;` (or `= 0;`) store.
    let u8_store_re = re(
        r"M2C_FIELD\(\s*([A-Za-z_]\w*)\s*,\s*u8\s*\*\s*,\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\)\s*=\s*0[uU]?\s*;",
    );
    let sm = finditer(&u8_store_re, clean, part.opening, part.end)
        .first()?
        .clone();
    let base = text(clean, sm[2].unwrap(), sm[3].unwrap());
    let off = text(clean, sm[4].unwrap(), sm[5].unwrap());
    let readback = format!("M2C_FIELD({base}, u8 *, {off})");

    // 3. Find derived temps `dvar = zvar (+/-) K;` assigned once after `zm`.
    let deriv_re = re(&format!(
        r"[ \t]*([A-Za-z_]\w*)\s*=\s*{z}\s*([+-])\s*(\d+|0[xX][0-9A-Fa-f]+)\s*;[ \t]*\n",
        z = zvar
    ));
    let mut derived: Vec<(String, String, usize, usize)> = Vec::new();
    for dm in finditer(&deriv_re, clean, zm[1].unwrap(), part.end) {
        let dvar = text(clean, dm[2].unwrap(), dm[3].unwrap());
        if dvar == zvar || address_taken(&clean[part.opening..part.end], &cs(&dvar)) {
            continue;
        }
        // Only if assigned once in the function.
        let any_assign = re(&format!(r"\b{d}\s*=(?!=)", d = dvar));
        if finditer(&any_assign, clean, part.opening, part.end).len() != 1 {
            continue;
        }
        let op = text(clean, dm[4].unwrap(), dm[5].unwrap());
        let imm = text(clean, dm[6].unwrap(), dm[7].unwrap());
        derived.push((
            dvar,
            format!("{readback} {op} {imm}"),
            dm[0].unwrap(),
            dm[1].unwrap(),
        ));
    }

    // Ensure `zvar` is assigned only once in the function.
    let any_z_assign = re(&format!(r"\b{z}\s*=(?!=)", z = zvar));
    if finditer(&any_z_assign, clean, part.opening, part.end).len() != 1 {
        return None;
    }

    let mut edits: Vec<(usize, usize, Vec<char>)> = Vec::new();
    let mut skip_ranges: Vec<(usize, usize)> = vec![(zm[0].unwrap(), zm[1].unwrap())];
    edits.push((zm[0].unwrap(), zm[1].unwrap(), vec![]));
    if let Some((ds, de)) = find_local_decl(clean, part.opening, zm[0].unwrap(), &zvar) {
        edits.push((ds, de, vec![]));
        skip_ranges.push((ds, de));
    }

    for (dvar, expr, as_s, as_e) in &derived {
        edits.push((*as_s, *as_e, vec![]));
        skip_ranges.push((*as_s, *as_e));
        if let Some((ds, de)) = find_local_decl(clean, part.opening, *as_s, dvar) {
            edits.push((ds, de, vec![]));
            skip_ranges.push((ds, de));
        }
        let use_re = re(&format!(r"\b{d}\b", d = dvar));
        for um in finditer(&use_re, clean, *as_e, part.end) {
            let (us, ue) = (um[0].unwrap(), um[1].unwrap());
            if !skip_ranges.iter().any(|&(rs, re)| us >= rs && ue <= re) {
                edits.push((us, ue, cs(expr)));
            }
        }
    }

    let z_use_re = re(&format!(r"\b{z}\b", z = zvar));
    for um in finditer(&z_use_re, clean, zm[1].unwrap(), part.end) {
        let (us, ue) = (um[0].unwrap(), um[1].unwrap());
        if !skip_ranges.iter().any(|&(rs, re)| us >= rs && ue <= re) {
            edits.push((us, ue, cs(&readback)));
        }
    }

    Some((edit(src, &edits), base))
}

/// If the function has both `M2C_FIELD(base, u16 *, off) = 1;` and
/// `M2C_FIELD(base, s16 *, off) = 1;`, rewrite the `u16 *` ones to `s16 *` so IDO `-O2`
/// shares a single constant-1 register.
fn unify_halfword_one_stores(src: &[char], name: &[char], base: &str) -> Vec<char> {
    let Some(part) = view(src, name) else {
        return src.to_vec();
    };
    let s16_re = re(&format!(
        r"M2C_FIELD\(\s*{b}\s*,\s*s16\s*\*\s*,\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*\)\s*=\s*1[uU]?\s*;",
        b = base
    ));
    if finditer(&s16_re, &part.clean, part.opening, part.end).is_empty() {
        return src.to_vec();
    }
    let u16_re = re(&format!(
        r"M2C_FIELD\(\s*{b}\s*,\s*(u16)\s*\*\s*,\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*\)\s*=\s*1[uU]?\s*;",
        b = base
    ));
    let matches = finditer(&u16_re, &part.clean, part.opening, part.end);
    if matches.is_empty() {
        return src.to_vec();
    }
    let edits: Vec<_> = matches
        .iter()
        .map(|m| (m[2].unwrap(), m[3].unwrap(), cs("s16")))
        .collect();
    edit(src, &edits)
}

/// Inline single-use call-result locals of the form:
///   `v = callee(...);`
///   `M2C_FIELD(base, T *, off) = v;`
///   `...v...` (immediately next statement, and no other uses of `v`)
fn inline_call_store_temps(src: &[char], name: &[char]) -> Vec<char> {
    let mut cur = src.to_vec();
    for _ in 0..16 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let decl_re = re(r"[ \t]*(?:s32|u32|s16|u16|s8|u8|M2C_UNK)\s+(temp_[A-Za-z0-9_]+)\s*;[ \t]*\n");
        let mut applied = false;
        for d in finditer(&decl_re, clean, part.opening, part.end) {
            let var = text(clean, d[2].unwrap(), d[3].unwrap());
            if address_taken(&clean[part.opening..part.end], &cs(&var)) {
                continue;
            }
            // Match `v = func(...); \n field = v; \n next_line`
            let pair_re = re(&format!(
                r"([ \t]*){v}\s*=\s*([A-Za-z_]\w*\([^;\n]*\))\s*;\s*\n[ \t]*(M2C_FIELD\([^;\n]+\))\s*=\s*{v}\s*;\s*\n",
                v = var
            ));
            let Some(pm) = finditer(&pair_re, clean, d[1].unwrap(), part.end)
                .first()
                .cloned()
            else {
                continue;
            };
            // Find the immediately following statement line.
            let next_start = pm[1].unwrap();
            let Some(rel_nl) = clean[next_start..part.end].iter().position(|&c| c == '\n') else {
                continue;
            };
            let next_end = next_start + rel_nl + 1;
            let use_re = re(&format!(r"\b{v}\b", v = var));
            let next_uses = finditer(&use_re, clean, next_start, next_end);
            if next_uses.is_empty() {
                continue;
            }
            // Total mentions: 1 decl + 2 in pair + next_uses.len().
            if count_ident(clean, part.opening, part.end, &var) != 3 + next_uses.len() {
                continue;
            }
            let indent = text(&cur, pm[2].unwrap(), pm[3].unwrap());
            let call_expr = text(&cur, pm[4].unwrap(), pm[5].unwrap());
            let field_expr = text(&cur, pm[6].unwrap(), pm[7].unwrap());
            let mut edits = vec![
                (d[0].unwrap(), d[1].unwrap(), vec![]),
                (
                    pm[0].unwrap(),
                    pm[1].unwrap(),
                    cs(&format!("{indent}{field_expr} = {call_expr};\n")),
                ),
            ];
            for u in next_uses {
                edits.push((u[0].unwrap(), u[1].unwrap(), cs(&field_expr)));
            }
            cur = edit(&cur, &edits);
            applied = true;
            break;
        }
        if !applied {
            break;
        }
    }
    cur
}

/// Collapse pointer aliases `alias = base + off; sp = alias; ... use(alias) ...` into
/// `sp = (sp_type)(base + off); ... use(sp) ...` when `alias` is only used before `sp` is next
/// reassigned.
fn collapse_sp_pointer_aliases(src: &[char], name: &[char]) -> Vec<char> {
    let mut cur = src.to_vec();
    for _ in 0..8 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let sp_decl_re = re(r"[ \t]*([A-Za-z_]\w*\s*\*)\s*(sp[0-9A-Fa-f]+)\s*;[ \t]*\n");
        let mut applied = false;
        for sd in finditer(&sp_decl_re, clean, part.opening, part.end) {
            let sp_ty = text(clean, sd[2].unwrap(), sd[3].unwrap())
                .trim()
                .to_string();
            let sp_var = text(clean, sd[4].unwrap(), sd[5].unwrap());
            let pair_re = re(&format!(
                r"([ \t]*)(temp_[A-Za-z0-9_]+)\s*=\s*([A-Za-z_]\w*\s*\+\s*(?:0[xX][0-9A-Fa-f]+|\d+))\s*;\s*\n[ \t]*{sp}\s*=\s*([A-Za-z_]\w*)\s*;\s*\n",
                sp = sp_var
            ));
            let Some(pm) = finditer(&pair_re, clean, sd[1].unwrap(), part.end)
                .into_iter()
                .find(|m| text(clean, m[4].unwrap(), m[5].unwrap()) == text(clean, m[8].unwrap(), m[9].unwrap()))
            else {
                continue;
            };
            let indent = text(&cur, pm[2].unwrap(), pm[3].unwrap());
            let alias = text(clean, pm[4].unwrap(), pm[5].unwrap());
            let expr = text(&cur, pm[6].unwrap(), pm[7].unwrap());
            if address_taken(&clean[part.opening..part.end], &cs(&alias)) {
                continue;
            }
            // Ensure `alias` is assigned only once.
            let any_alias_assign = re(&format!(r"\b{a}\s*=(?!=)", a = alias));
            if finditer(&any_alias_assign, clean, part.opening, part.end).len() != 1 {
                continue;
            }
            let Some((ad_s, ad_e)) = find_local_decl(clean, part.opening, pm[0].unwrap(), &alias)
            else {
                continue;
            };
            // Ensure no use of `alias` before `pm`.
            let alias_use_re = re(&format!(r"\b{a}\b", a = alias));
            if !finditer(&alias_use_re, clean, ad_e, pm[0].unwrap()).is_empty() {
                continue;
            }
            // Find next assignment to `sp_var` after `pm`; all uses of `alias` must precede it.
            let sp_reassign_re = re(&format!(r"\b{sp}\s*=(?!=)", sp = sp_var));
            let limit = finditer(&sp_reassign_re, clean, pm[1].unwrap(), part.end)
                .first()
                .map_or(part.end, |m| m[0].unwrap());
            let all_uses = finditer(&alias_use_re, clean, pm[1].unwrap(), part.end);
            if all_uses.is_empty() || all_uses.iter().any(|m| m[1].unwrap() > limit) {
                continue;
            }
            let mut edits = vec![
                (ad_s, ad_e, vec![]),
                (
                    pm[0].unwrap(),
                    pm[1].unwrap(),
                    cs(&format!("{indent}{sp_var} = ({sp_ty})({expr});\n")),
                ),
            ];
            for u in all_uses {
                edits.push((u[0].unwrap(), u[1].unwrap(), cs(&sp_var)));
            }
            cur = edit(&cur, &edits);
            applied = true;
            break;
        }
        if !applied {
            break;
        }
    }
    cur
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: HashSet<Vec<char>> = HashSet::new();

    let unwrapped = unwrap_do_while_fences(source, name);
    let Some((after_readback, base)) = replace_zero_byte_readback(&unwrapped, name) else {
        return out;
    };

    let unified = unify_halfword_one_stores(&after_readback, name, &base);
    let inlined = inline_call_store_temps(&unified, name);
    let full = collapse_sp_pointer_aliases(&inlined, name);

    if full != source && seen.insert(full.clone()) {
        out.push((cs(FAMILY), full));
    }
    if unified != source && seen.insert(unified.clone()) {
        out.push((cs(FAMILY), unified));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_zero_byte_readback_frame.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_zero_byte_readback_and_shrinks_ido_frame() {
        let src = cs(r#"s32 func_test(u8 *arg0, s32 arg1) {
    f32 *sp30;
    f32 *temp_a0;
    s16 temp_a2;
    s16 temp_v0;
    s16 temp_v1;
    s32 temp_v0_2;

    temp_v0 = 0 & 0xFF;
    temp_v1 = temp_v0 - 1;
    temp_a2 = temp_v0 + 1;
    M2C_FIELD(arg0, s32 *, 0) = arg1;
    M2C_FIELD(arg0, u16 *, 4) = 1;
    do { M2C_FIELD(arg0, u16 *, 6) = 1;
    M2C_FIELD(arg0, u8 *, 0xA4) = 0U;
    M2C_FIELD(arg0, s16 *, 0xA6) = temp_v1;
    M2C_FIELD(arg0, s16 *, 0xA8) = temp_v0;
    M2C_FIELD(arg0, s16 *, 0xAA) = temp_a2;
    M2C_FIELD(arg0, s16 *, 0x160) = 1; } while (0);
    temp_v0_2 = func_A();
    M2C_FIELD(arg0, s32 *, 0xC) = temp_v0_2;
    func_B(temp_v0_2, 9);
    temp_a0 = arg0 + 0x24;
    sp30 = temp_a0;
    func_C(temp_a0);
    func_D(sp30);
    return 1;
}
"#);
        let res = variants(&src, &cs("func_test"));
        assert!(!res.is_empty(), "expected at least one variant");
        let cand: String = res[0].1.iter().collect();
        assert!(!cand.contains("temp_v0"));
        assert!(!cand.contains("temp_v1"));
        assert!(!cand.contains("temp_a2"));
        assert!(!cand.contains("temp_v0_2"));
        assert!(!cand.contains("temp_a0"));
        assert!(!cand.contains("do {"));
        assert!(cand.contains("M2C_FIELD(arg0, s16 *, 4) = 1;"));
        assert!(cand.contains("M2C_FIELD(arg0, s16 *, 6) = 1;"));
        assert!(cand.contains("M2C_FIELD(arg0, s16 *, 0xA6) = M2C_FIELD(arg0, u8 *, 0xA4) - 1;"));
        assert!(cand.contains("M2C_FIELD(arg0, s16 *, 0xA8) = M2C_FIELD(arg0, u8 *, 0xA4);"));
        assert!(cand.contains("M2C_FIELD(arg0, s16 *, 0xAA) = M2C_FIELD(arg0, u8 *, 0xA4) + 1;"));
        assert!(cand.contains("M2C_FIELD(arg0, s32 *, 0xC) = func_A();"));
        assert!(cand.contains("func_B(M2C_FIELD(arg0, s32 *, 0xC), 9);"));
        assert!(cand.contains("sp30 = (f32 *)(arg0 + 0x24);"));
        assert!(cand.contains("func_C(sp30);"));
    }

    #[test]
    fn ignores_function_without_zero_mask() {
        let src = cs("void f(u8 *arg0) {\n    M2C_FIELD(arg0, u8 *, 0xA4) = 0U;\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
