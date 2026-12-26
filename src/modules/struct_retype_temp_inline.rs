//! Rust-only repair: combine `struct_retype_raw_offsets` with inlining single-def
//! switch-subject field-read locals (`t = ((PtrRec_p *) p)->f4; ... switch (t)`) and
//! single-def pointer-offset locals (`q = p + 0x48;`) that inflate IDO stack frames.
//!
//! Under IDO 7.1 `-O2`, every declared top-level local reserves a stack home slot, and a
//! named local holding a switch subject is promoted to `$v0` instead of `$t0`. Removing
//! `temp_t0` before typing `arg0` as a struct fails because `M2C_FIELD(arg0, s8 *, ...)`
//! aliases `M2C_FIELD(arg0, u32 *, 4)` and blocks hoisting the switch load past byte
//! stores; typing `arg0` as a struct alone leaves `temp_t0` and `temp_a0` in place with
//! no score change. Combining struct retyping with inlining both locals in one child
//! closes `func_802C49A0` (492 insns, `ido-7.1 -O2`) directly from score 21 to 0.
//!
//! Hypothesis (unconfirmed in proprietary IDO source): IDO's alias analysis disambiguates
//! distinct fields of a typed struct pointer (`PtrRec_arg0`), allowing `switch (p->f4)`
//! to hoist above `s8` field stores once `temp_t0` is dropped, and dropping both locals
//! removes 8 bytes of unused frame slots (`0x40` -> `0x38`).

use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "struct_retype_temp_inline",
    families: &["struct_retype_temp_inline"],
    needs: &["source", "name"],
    order: 168,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "struct_retype_temp_inline";
const LIMIT: usize = 6;

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn word_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn word_positions(text: &str, word: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let at = from + i;
        let end = at + word.len();
        let before = at == 0 || !word_char(bytes[at - 1]);
        let after = end >= bytes.len() || !word_char(bytes[end]);
        if before && after {
            out.push(at);
        }
        from = at + word.len().max(1);
    }
    out
}

fn replace_word(text: &str, word: &str, ty: &str, sum: &str) -> String {
    let positions = word_positions(text, word);
    if positions.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + positions.len() * (sum.len() + ty.len() + 6));
    let mut last = 0;
    for pos in positions {
        out.push_str(&text[last..pos]);
        out.push_str(&summed(text, pos, word, ty, sum));
        last = pos + word.len();
    }
    out.push_str(&text[last..]);
    out
}

fn is_int_literal(s: &str) -> bool {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit())
    } else {
        !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
    }
}

/// `expr` where the local `name` of type `ty` stood in `text` at `at`: bare when a call's argument, an assignment's side or
/// parentheses hold it alone, in parentheses after a cast (which binds tighter than the `+`: `(Rec *) p + 0x10` is
/// `0x10` records on), and as the local's own type elsewhere, `*q` or `q[2]`, since `p` may point at another.
fn summed(text: &str, at: usize, name: &str, ty: &str, expr: &str) -> String {
    let before = text[..at].trim_end();
    let after = text[at + name.len()..].trim_start();
    if before.ends_with(['(', ',', '=', '[']) && after.starts_with([')', ',', ';', ']']) {
        return expr.to_string();
    }
    let cast = before.strip_suffix(')').is_some_and(|b| b.trim_end().ends_with('*') && b.rfind('(').is_some_and(|o| !b[o..].contains(')')));
    if cast || ty.split_whitespace().collect::<String>() == "void*" {
        format!("({expr})")
    } else {
        format!("(({ty}) ({expr}))")
    }
}

/// Match a simple local declaration line `T var;` or `T *var;`.
fn decl_var(line: &str) -> Option<(String, bool)> {
    let t = line.trim();
    let body = t.strip_suffix(';')?;
    if body.contains(['(', ')', '=', ',', '#', '[', ']', '{', '}']) {
        return None;
    }
    let is_ptr = body.contains('*');
    let name = body
        .rsplit(|c: char| c.is_whitespace() || c == '*')
        .next()?;
    if !is_ident(name) {
        return None;
    }
    let prefix = body.strip_suffix(name)?.trim();
    if prefix.is_empty()
        || prefix.starts_with("return")
        || prefix.starts_with("goto")
        || prefix.starts_with("extern")
        || prefix.starts_with("typedef")
    {
        return None;
    }
    Some((name.to_string(), is_ptr))
}

/// Match `lhs = rhs;` alone on a line (not `==`, `+=`, etc.).
fn assign_line(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    let body = t.strip_suffix(';')?;
    let (lhs, rhs) = body.split_once('=')?;
    let lhs = lhs.trim();
    let rhs = rhs.trim();
    if rhs.starts_with('=')
        || lhs.ends_with(['!', '<', '>', '+', '-', '*', '/', '%', '&', '|', '^'])
        || !is_ident(lhs)
    {
        return None;
    }
    Some((lhs, rhs))
}

/// Match `((PtrRec_X *) p)->fOFF` (a typed struct member read emitted by `struct_retype_raw_offsets`).
fn is_ptr_rec_field(expr: &str) -> bool {
    let Some(rest) = expr.strip_prefix("((PtrRec_") else {
        return false;
    };
    let Some((_, after_arrow)) = rest.split_once(")->") else {
        return false;
    };
    is_ident(after_arrow)
}

/// Match `p + 0x48` or `p + 72` (pointer plus positive integer literal).
fn offset_ptr_rhs(expr: &str) -> Option<(&str, &str)> {
    let (base, off) = expr.split_once('+')?;
    let base = base.trim();
    let off = off.trim();
    if is_ident(base) && is_int_literal(off) {
        Some((base, off))
    } else {
        None
    }
}

/// Inline a single-def, single-use switch-subject local whose RHS is `((PtrRec_X *) p)->fOFF`,
/// when all statements between the assignment and `switch (var)` are plain field stores to
/// other fields (no calls, no jumps, no writes to the same field).
fn inline_switch_field_temp(src: &str) -> Option<String> {
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    for (decl_idx, line) in lines.iter().enumerate() {
        let Some((var, is_ptr)) = decl_var(line) else {
            continue;
        };
        if is_ptr {
            continue;
        }
        let mut assign_idx = None;
        let mut rhs_expr = "";
        let mut switch_idx = None;
        let mut occ_lines = vec![];
        for (i, l) in lines.iter().enumerate() {
            if !word_positions(l, &var).is_empty() {
                occ_lines.push(i);
            }
            if i > decl_idx {
                if let Some((lhs, rhs)) = assign_line(l) {
                    if lhs == var && is_ptr_rec_field(rhs) {
                        assign_idx = Some(i);
                        rhs_expr = rhs;
                    }
                }
                let trimmed = l.trim();
                let expected = format!("switch ({var})");
                if trimmed.starts_with(&expected) {
                    switch_idx = Some(i);
                }
            }
        }
        let (Some(ai), Some(si)) = (assign_idx, switch_idx) else {
            continue;
        };
        if ai >= si || occ_lines != vec![decl_idx, ai, si] {
            continue;
        }
        // Check that nothing between `ai` and `si` writes `rhs_expr` or makes a call / control flow.
        let safe = lines[ai + 1..si].iter().all(|l| {
            let t = l.trim();
            if t.is_empty() {
                return true;
            }
            if t.contains(rhs_expr) {
                return false;
            }
            // Allow plain `((PtrRec_...) ...)->f... = ...;` assignments only.
            t.starts_with("((PtrRec_") && t.contains(" = ") && t.ends_with(';') && !t.contains("switch")
        });
        if !safe {
            continue;
        }
        let mut out = String::with_capacity(src.len());
        for (i, l) in lines.iter().enumerate() {
            if i == decl_idx || i == ai {
                continue;
            }
            if i == si {
                let from = format!("switch ({var})");
                let to = format!("switch ({rhs_expr})");
                out.push_str(&l.replacen(&from, &to, 1));
            } else {
                out.push_str(l);
            }
        }
        return Some(out);
    }
    None
}

/// Inline a single-def pointer-offset local `T *var; ... var = base + K;` into all its uses.
fn inline_offset_ptr_temp(src: &str) -> Option<String> {
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    for (decl_idx, line) in lines.iter().enumerate() {
        let Some((var, is_ptr)) = decl_var(line) else {
            continue;
        };
        if !is_ptr {
            continue;
        }
        let ty = line.trim().trim_end_matches(';').trim_end().strip_suffix(var.as_str()).unwrap_or("").trim();
        let mut assign_idx = None;
        let mut base_ident = "";
        let mut rhs_expr = "";
        let mut bad = false;
        let mut use_count = 0usize;
        let mut last_use_idx = 0usize;
        for (i, l) in lines.iter().enumerate() {
            if i <= decl_idx {
                continue;
            }
            let positions = word_positions(l, &var);
            if positions.is_empty() {
                continue;
            }
            if let Some((lhs, rhs)) = assign_line(l) {
                if lhs == var {
                    if assign_idx.is_some() {
                        bad = true;
                        break;
                    }
                    if let Some((base, _off)) = offset_ptr_rhs(rhs) {
                        assign_idx = Some(i);
                        base_ident = base;
                        rhs_expr = rhs;
                        continue;
                    } else {
                        bad = true;
                        break;
                    }
                }
            }
            // Reject address-of or increment/decrement on `var`.
            if l.contains(&format!("&{var}"))
                || l.contains(&format!("{var}++"))
                || l.contains(&format!("{var}--"))
                || l.contains(&format!("++{var}"))
                || l.contains(&format!("--{var}"))
            {
                bad = true;
                break;
            }
            if assign_idx.is_none() {
                bad = true; // read above its assignment: the last round's value
                break;
            }
            use_count += positions.len();
            last_use_idx = i;
        }
        let Some(ai) = assign_idx else {
            continue;
        };
        if bad || use_count == 0 || last_use_idx < ai {
            continue;
        }
        // Make sure `base_ident` is not reassigned between `ai` and `last_use_idx`.
        let base_reassigned = lines[ai + 1..=last_use_idx].iter().any(|l| {
            super::local_inline_repairs::changed(base_ident, &cs(l))
        });
        if base_reassigned {
            continue;
        }
        let mut out = String::with_capacity(src.len());
        for (i, l) in lines.iter().enumerate() {
            if i == decl_idx || i == ai {
                continue;
            }
            if i > ai && !word_positions(l, &var).is_empty() {
                out.push_str(&replace_word(l, &var, ty, rhs_expr));
            } else {
                out.push_str(l);
            }
        }
        return Some(out);
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut bases: Vec<String> = vec![];
    if let Some(retyped) = super::struct_retype_raw_offsets::variants(source, name) {
        for (_, text) in retyped {
            bases.push(text.into_iter().collect());
        }
    }
    let raw: String = source.iter().collect();
    if raw.contains("((PtrRec_") {
        bases.push(raw);
    }

    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let family = cs(FAMILY);

    let mut push = |cand: String| {
        if out.len() < LIMIT && seen.insert(cand.clone()) {
            out.push((family.clone(), cs(&cand)));
        }
    };

    for base in bases {
        let sw = inline_switch_field_temp(&base);
        let ptr = inline_offset_ptr_temp(&base);
        if let (Some(sw_s), Some(_)) = (&sw, &ptr) {
            if let Some(both) = inline_offset_ptr_temp(sw_s) {
                push(both);
            }
        }
        if let Some(sw_s) = sw {
            push(sw_s);
        }
        if let Some(ptr_s) = ptr {
            push(ptr_s);
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "struct_retype_temp_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern s32 D_8032AA74;
void func_test(u8 *arg0, s32 arg1, s32 arg2, s32 arg3) {
    void *temp_a0;
    u32 temp_t0;
    s32 sp34;

    M2C_FIELD(arg0, s32 *, 0) = D_8032AA74;
    temp_a0 = arg0 + 0x48;
    M2C_FIELD(temp_a0, s32 *, -0x44) = arg1;
    copy_matrix(temp_a0, arg2);
    M2C_FIELD(arg0, s32 *, 0x8C) = arg3;
    helper(temp_a0, &sp34);
    temp_t0 = M2C_FIELD(arg0, u32 *, 4);
    M2C_FIELD(arg0, s32 *, 0xE4) = 0;
    M2C_FIELD(arg0, s8 *, 0x174) = 0;
    switch (temp_t0) {
    case 0:
        M2C_FIELD(arg0, f32 *, 0x150) = 1.0f;
        return;
    default:
        return;
    }
}
";

    #[test]
    fn retypes_and_inlines_switch_and_offset_ptr_temps() {
        let res = variants(&cs(SRC), &cs("func_test"));
        assert!(!res.is_empty());
        let combined: String = res[0].1.iter().collect();
        assert!(combined.contains("typedef struct {"), "{combined}");
        assert!(combined.contains("switch (((PtrRec_arg0 *) arg0)->f4) {"), "{combined}");
        assert!(combined.contains("M2C_FIELD(arg0 + 0x48, s32 *, -0x44) = arg1;"), "{combined}");
        assert!(combined.contains("copy_matrix(arg0 + 0x48, arg2);"), "{combined}");
        assert!(combined.contains("helper(arg0 + 0x48, &sp34);"), "{combined}");
        assert!(!combined.contains("temp_t0"), "{combined}");
        assert!(!combined.contains("temp_a0"), "{combined}");
    }

    fn offset_child(body: &str) -> String {
        inline_offset_ptr_temp(&format!("void f(u8 *p) {{\n    f32 *q;\n{body}}}\n")).unwrap_or_default()
    }

    #[test]
    fn a_sum_after_a_cast_or_beside_an_operator_keeps_its_address() {
        let made = offset_child("    q = p + 0x10;\n    ((PtrRec_q *) q)->f6 = 0;\n    q[2] = 1.0f;\n    *q = 2.0f;\n    g(q);\n");
        assert!(made.contains("((PtrRec_q *) (p + 0x10))->f6 = 0;"), "{made}");
        assert!(made.contains("((f32 *) (p + 0x10))[2] = 1.0f;") && made.contains("*((f32 *) (p + 0x10)) = 2.0f;"), "{made}");
        assert!(made.contains("g(p + 0x10);"), "{made}");
    }

    #[test]
    fn a_base_that_steps_before_the_last_use_is_left() {
        assert_eq!(offset_child("    q = p + 0x10;\n    g(q);\n    p += 8;\n    g(q);\n"), "");
        assert_eq!(offset_child("    g(q);\n    q = p + 0x10;\n    g(q);\n"), "");
    }

    #[test]
    fn skips_when_switch_field_written_before_switch() {
        let src = SRC.replace(
            "    M2C_FIELD(arg0, s8 *, 0x174) = 0;\n",
            "    M2C_FIELD(arg0, u32 *, 4) = 2;\n",
        );
        let res = variants(&cs(&src), &cs("func_test"));
        // Offset-ptr inline still applies, but switch-temp inline must not.
        assert!(res.iter().all(|(_, t)| {
            let s: String = t.iter().collect();
            s.contains("switch (temp_t0)")
        }));
    }
}
