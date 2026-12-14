//! Rust-only repair: push an unsigned narrow cast onto the variable operand of an add/sub
//! stored into a narrow (8-bit or 16-bit) destination.
//!
//! Example:
//!   `*(s8 *)((s8 *)arg0 + 0x32) = (s8) (var_v1 - 1);`
//!   -> `*(s8 *)((s8 *)arg0 + 0x32) = (u8) var_v1 - 1;`
//!
//! Hypothesis (observed on IDO 7.1 `-O2`, not confirmed in compiler source):
//! Casting the variable operand to `(u8)` / `(u16)` before `+ K` or `- K` in a narrow store
//! causes IDO's `ugen` to consume a round-robin temp register (e.g. `$t0`) for the unsigned
//! narrowing before eliminating the redundant mask on `sb`/`sh`, shifting subsequent round-robin
//! temp registers by +1 (`$t0..$t4` -> `$t1..$t5`) while preserving identical low-8/16-bit
//! modular arithmetic.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_store_unsigned_operand_cast",
    families: &["narrow_store_unsigned_operand_cast"],
    needs: &["source", "name"],
    order: 86,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "narrow_store_unsigned_operand_cast";
const MAX_VARIANTS: usize = 16;

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn narrow_unsigned_for_type(ty: &str) -> Option<&'static str> {
    let norm: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    match norm.as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => Some("u8"),
        "s16" | "u16" | "short" | "signed short" | "unsigned short" => Some("u16"),
        _ => None,
    }
}

fn narrow_arrays(clean: &[char]) -> Vec<(String, &'static str)> {
    let pat = re(
        r"(?:^|[;{}\n])\s*(?:extern\s+)?(s8|u8|s16|u16|signed\s+char|unsigned\s+char|signed\s+short|unsigned\s+short|char|short)\s+([A-Za-z_]\w*)\s*\[",
    );
    let mut out = vec![];
    for m in finditer(&pat, clean, 0, clean.len()) {
        let ty = to_string(&clean[m[2].unwrap()..m[3].unwrap()]);
        let name = to_string(&clean[m[4].unwrap()..m[5].unwrap()]);
        if let Some(u) = narrow_unsigned_for_type(&ty) {
            if let Some(entry) = out.iter_mut().find(|(k, _)| *k == name) {
                entry.1 = u;
            } else {
                out.push((name, u));
            }
        }
    }
    out
}

fn lhs_narrow_unsigned(lhs: &str, arrays: &[(String, &'static str)]) -> Option<&'static str> {
    let l = lhs.trim();
    let deref = re(
        r"^\(?\s*\*\s*\(\s*(s8|u8|s16|u16|signed\s+char|unsigned\s+char|signed\s+short|unsigned\s+short|char|short)\s*\*\s*\)",
    );
    let lc = cs(l);
    if let Some(m) = deref.match_at(&lc, 0) {
        let ty = to_string(&lc[m[2].unwrap()..m[3].unwrap()]);
        return narrow_unsigned_for_type(&ty);
    }
    let m2c = re(
        r"^\s*M2C_FIELD\s*\([^,]+,\s*(s8|u8|s16|u16|signed\s+char|unsigned\s+char|signed\s+short|unsigned\s+short|char|short)\s*\*\s*,",
    );
    if let Some(m) = m2c.match_at(&lc, 0) {
        let ty = to_string(&lc[m[2].unwrap()..m[3].unwrap()]);
        return narrow_unsigned_for_type(&ty);
    }
    let idx = re(r"^\(?\s*([A-Za-z_]\w*)\s*\[");
    if let Some(m) = idx.match_at(&lc, 0) {
        let name = to_string(&lc[m[2].unwrap()..m[3].unwrap()]);
        if let Some((_, u)) = arrays.iter().find(|(k, _)| *k == name) {
            return Some(*u);
        }
    }
    None
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (i, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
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

/// Parses either `(narrow_ty) (ident +/- const)` or plain `ident +/- const`.
/// Returns `(optional_outer_cast, ident, op, constant)`.
fn parse_rhs_add_sub(rhs: &str) -> Option<(Option<String>, String, String, String)> {
    let trimmed = rhs.trim();
    let cast_pat = re(
        r"^\(\s*(s8|u8|s16|u16|signed\s+char|unsigned\s+char|signed\s+short|unsigned\s+short|char|short)\s*\)\s*(.+)$",
    );
    let tc = cs(trimmed);
    let (outer_cast, inner_raw) = if let Some(m) = cast_pat.match_at(&tc, 0) {
        let ty = to_string(&tc[m[2].unwrap()..m[3].unwrap()]);
        let rest = to_string(&tc[m[4].unwrap()..m[5].unwrap()]);
        (Some(ty), rest)
    } else {
        (None, trimmed.to_string())
    };

    let inner = strip_outer_parens(&inner_raw);
    let expr_pat = re(
        r"^([A-Za-z_]\w*)\s*([+-])\s*((?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*)$",
    );
    let ic = cs(inner);
    let m = expr_pat.match_at(&ic, 0)?;
    let ident = to_string(&ic[m[2].unwrap()..m[3].unwrap()]);
    let op = to_string(&ic[m[4].unwrap()..m[5].unwrap()]);
    let constant = to_string(&ic[m[6].unwrap()..m[7].unwrap()]);
    Some((outer_cast, ident, op, constant))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let arrays = narrow_arrays(clean);
    let stmt_pat = re(r"(?<![=!<>+\-*/&|^%])([^;{}=\n][^;{}=]*?)\s=\s([^;{}=][^;{}]*?);");

    let mut out = vec![];
    let mut seen = HashSet::new();
    let mut all_edits: Vec<(usize, usize, Vec<char>)> = vec![];

    for m in finditer(&stmt_pat, clean, part.opening, part.end) {
        if out.len() >= MAX_VARIANTS {
            break;
        }
        let lhs = to_string(&clean[m[2].unwrap()..m[3].unwrap()]);
        let rhs_lo = m[4].unwrap();
        let rhs_hi = m[5].unwrap();
        let rhs = to_string(&source[rhs_lo..rhs_hi]);

        let Some((outer_cast, ident, op, constant)) = parse_rhs_add_sub(&rhs) else {
            continue;
        };
        let lhs_u = lhs_narrow_unsigned(&lhs, &arrays);
        let cast_u = outer_cast
            .as_deref()
            .and_then(narrow_unsigned_for_type);

        let replacement = match (lhs_u, outer_cast, cast_u) {
            (Some(u), _, _) => format!("({u}) {ident} {op} {constant}"),
            (None, Some(outer), Some(u)) => format!("({outer}) (({u}) {ident} {op} {constant})"),
            _ => continue,
        };
        if replacement == rhs.trim() {
            continue;
        }
        let rep_chars = cs(&replacement);
        let cand = edit(source, &[(rhs_lo, rhs_hi, rep_chars.clone())]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
            all_edits.push((rhs_lo, rhs_hi, rep_chars));
        }
    }

    if all_edits.len() > 1 && out.len() < MAX_VARIANTS {
        let cand = edit(source, &all_edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_store_unsigned_operand_cast.variants" => {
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
    fn rewrites_signed_byte_store_subtract_to_u8_operand_cast() {
        let src = cs(
            "void func_802C9D00(void *arg0) {\n    s32 var_v1;\n    *(s8 *)((s8 *)arg0 + 0x32) = (s8) (var_v1 - 1);\n}\n",
        );
        let res = variants(&src, &cs("func_802C9D00"));
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].0, cs(FAMILY));
        assert!(to_string(&res[0].1)
            .contains("*(s8 *)((s8 *)arg0 + 0x32) = (u8) var_v1 - 1;"));
    }

    #[test]
    fn rewrites_halfword_store_without_outer_cast() {
        let src = cs(
            "void f(void *p, s32 n) {\n    *(s16 *)((s8 *)p + 4) = n + 2;\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        assert!(to_string(&res[0].1).contains("*(s16 *)((s8 *)p + 4) = (u16) n + 2;"));
    }

    #[test]
    fn preserves_outer_cast_on_struct_member_store() {
        let src = cs(
            "void f(Obj *p, s32 n) {\n    p->x32 = (s8) (n - 1);\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        assert!(to_string(&res[0].1).contains("p->x32 = (s8) ((u8) n - 1);"));
    }

    #[test]
    fn skips_word_stores_without_narrow_cast() {
        let src = cs(
            "void f(void *p, s32 n) {\n    *(s32 *)((s8 *)p + 4) = n - 1;\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }
}
