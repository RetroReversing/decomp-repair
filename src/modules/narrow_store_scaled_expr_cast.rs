//! Rust-only repair: cast the inner parenthesized add/sub expression of a power-of-two scaled
//! narrow (8-bit or 16-bit) store to its signed narrow type before the `* 2^k` or `<< k` scale.
//!
//! Example:
//!   `arg0->vtrans[0] = (arg0->clipLeft + (w >> 1)) * 4;`
//!   `arg0->vtrans[1] = ((0xF0 - arg0->clipTop) - (h >> 1)) * 4;`
//!   ->
//!   `arg0->vtrans[0] = (s16)(arg0->clipLeft + (w >> 1)) * 4;`
//!   `arg0->vtrans[1] = (s16)((0xF0 - arg0->clipTop) - (h >> 1)) * 4;`
//!
//! Hypothesis (observed on IDO 7.1 `-O2`, not confirmed in compiler source):
//! Casting the parenthesized sum/difference to `(s16)` (or `(s8)`) before multiplying by a
//! power of two (`* 4`, `<< 2`) inside a narrow `sh`/`sb` store emits a sign-extension pair
//! (`sll 16; sra 16`) that consumes two slots from IDO `ugen`'s round-robin temporary register
//! ring before the narrow store eliminates the redundant narrowing (since `((s16)x * 4) & 0xFFFF
//! == (x * 4) & 0xFFFF`). The resulting register rotation shifts subsequent temporaries and can
//! also introduce a WAR anti-dependence that guides `as1` to schedule earlier halfword stores
//! ahead of later arithmetic.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_store_scaled_expr_cast",
    families: &["narrow_store_scaled_expr_cast"],
    needs: &["source", "name"],
    order: 86,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "narrow_store_scaled_expr_cast";
const MAX_VARIANTS: usize = 16;

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn narrow_signed_for_type(ty: &str) -> Option<&'static str> {
    let norm: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    match norm.as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => Some("s8"),
        "s16" | "u16" | "short" | "signed short" | "unsigned short" => Some("s16"),
        _ => None,
    }
}

/// Collects narrow array and struct field names declared in the translation unit.
fn narrow_decl_names(clean: &[char]) -> Vec<(String, &'static str)> {
    let pat = re(
        r"(?:^|[;{}\n])\s*(?:extern\s+)?(s8|u8|s16|u16|signed\s+char|unsigned\s+char|signed\s+short|unsigned\s+short|char|short)\s+([A-Za-z_]\w*)\s*(?:\[|;)",
    );
    let mut out: Vec<(String, &'static str)> = vec![];
    for m in finditer(&pat, clean, 0, clean.len()) {
        let ty = to_string(&clean[m[2].unwrap()..m[3].unwrap()]);
        let name = to_string(&clean[m[4].unwrap()..m[5].unwrap()]);
        if let Some(s_ty) = narrow_signed_for_type(&ty) {
            if let Some(entry) = out.iter_mut().find(|(k, _)| *k == name) {
                entry.1 = s_ty;
            } else {
                out.push((name, s_ty));
            }
        }
    }
    out
}

fn lhs_narrow_signed(lhs: &str, decls: &[(String, &'static str)]) -> Option<&'static str> {
    let l = lhs.trim();
    let lc = cs(l);
    let deref = re(
        r"^\(?\s*\*\s*\(\s*(s8|u8|s16|u16|signed\s+char|unsigned\s+char|signed\s+short|unsigned\s+short|char|short)\s*\*\s*\)",
    );
    if let Some(m) = deref.match_at(&lc, 0) {
        let ty = to_string(&lc[m[2].unwrap()..m[3].unwrap()]);
        return narrow_signed_for_type(&ty);
    }
    let m2c = re(
        r"^\s*M2C_FIELD\s*\([^,]+,\s*(s8|u8|s16|u16|signed\s+char|unsigned\s+char|signed\s+short|unsigned\s+short|char|short)\s*\*\s*,",
    );
    if let Some(m) = m2c.match_at(&lc, 0) {
        let ty = to_string(&lc[m[2].unwrap()..m[3].unwrap()]);
        return narrow_signed_for_type(&ty);
    }
    // Struct member access (e.g. `arg0->vtrans[0]`, `vp.vtrans[1]`, `p->x`)
    let member = re(r"(?:->|\.)\s*([A-Za-z_]\w*)\s*(?:\[[^\[\]]*\])?\s*$");
    if let Some(m) = finditer(&member, &lc, 0, lc.len()).last() {
        let name = to_string(&lc[m[2].unwrap()..m[3].unwrap()]);
        if let Some((_, s_ty)) = decls.iter().find(|(k, _)| *k == name) {
            return Some(*s_ty);
        }
    }
    // Plain array subscript (e.g. `vtrans[0]`)
    let idx = re(r"^\(?\s*([A-Za-z_]\w*)\s*\[");
    if let Some(m) = idx.match_at(&lc, 0) {
        let name = to_string(&lc[m[2].unwrap()..m[3].unwrap()]);
        if let Some((_, s_ty)) = decls.iter().find(|(k, _)| *k == name) {
            return Some(*s_ty);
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

fn parse_int_literal(s: &str) -> Option<u64> {
    let t = s.trim().trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u64>().ok()
    }
}

/// Parses `[(narrow_cast)] (inner_add_sub) (* | <<) const` where `*` is a power of two >= 2
/// or `<<` is a shift by 1..15.
/// Returns `(optional_outer_cast, inner_expr, op, scale_text)`.
fn parse_scaled_paren_rhs(rhs: &str) -> Option<(Option<String>, String, String, String)> {
    let trimmed = rhs.trim();
    let cast_pat = re(
        r"^\(\s*(s8|u8|s16|u16|signed\s+char|unsigned\s+char|signed\s+short|unsigned\s+short|char|short)\s*\)\s*(.+)$",
    );
    let tc = cs(trimmed);
    let (outer_cast, rest_raw) = if let Some(m) = cast_pat.match_at(&tc, 0) {
        let ty = to_string(&tc[m[2].unwrap()..m[3].unwrap()]);
        let rest = to_string(&tc[m[4].unwrap()..m[5].unwrap()]);
        // If `rest` is `(inner) * K` (not wrapped in outer parens), then `(s16)(inner) * K` is
        // already cast on the inner expression — skip it!
        if rest.trim().starts_with('(') {
            let stripped = strip_outer_parens(&rest);
            if stripped == rest.trim() {
                return None;
            }
        }
        (Some(ty), rest)
    } else {
        (None, trimmed.to_string())
    };

    let body = strip_outer_parens(&rest_raw);
    if !body.starts_with('(') {
        return None;
    }

    // Find matching closing paren for the leading `(`
    let mut depth = 0i32;
    let mut close_idx = None;
    for (i, ch) in body.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    close_idx = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close_idx?;
    let inner = body[1..close].trim();
    if inner.is_empty() || !(inner.contains('+') || inner.contains('-')) {
        return None;
    }

    let after = body[close + 1..].trim();
    let scale_pat = re(r"^(\*|<<)\s*((?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*)$");
    let ac = cs(after);
    let m = scale_pat.match_at(&ac, 0)?;
    let op = to_string(&ac[m[2].unwrap()..m[3].unwrap()]);
    let scale_text = to_string(&ac[m[4].unwrap()..m[5].unwrap()]);
    let val = parse_int_literal(&scale_text)?;
    let valid_scale = match op.as_str() {
        "*" => val >= 2 && val.is_power_of_two(),
        "<<" => (1..=15).contains(&val),
        _ => false,
    };
    if !valid_scale {
        return None;
    }

    Some((outer_cast, inner.to_string(), op, scale_text))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let decls = narrow_decl_names(clean);
    let stmt_pat = re(r"(?<![=!<>+\-*/&|^%])([^;{}=\n][^;{}=]*?)\s=\s([^;{}=][^;{}]*?);");

    let mut singles: Vec<(usize, usize, Vec<char>)> = vec![];

    for m in finditer(&stmt_pat, clean, part.opening, part.end) {
        let lhs = to_string(&clean[m[2].unwrap()..m[3].unwrap()]);
        let rhs_lo = m[4].unwrap();
        let rhs_hi = m[5].unwrap();
        let rhs = to_string(&source[rhs_lo..rhs_hi]);

        let Some((outer_cast, inner, op, scale_text)) = parse_scaled_paren_rhs(&rhs) else {
            continue;
        };
        let lhs_s = lhs_narrow_signed(&lhs, &decls);
        let cast_s = outer_cast
            .as_deref()
            .and_then(narrow_signed_for_type);
        let Some(s_ty) = lhs_s.or(cast_s) else {
            continue;
        };

        let replacement = format!("({s_ty})({inner}) {op} {scale_text}");
        if replacement == rhs.trim() {
            continue;
        }
        singles.push((rhs_lo, rhs_hi, cs(&replacement)));
    }

    let mut out = vec![];
    let mut seen = HashSet::new();

    // Offer the combined multi-site edit first when 2+ sites match (e.g. X and Y viewport trans).
    if singles.len() > 1 {
        let cand = edit(source, &singles);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    for (lo, hi, rep) in singles {
        if out.len() >= MAX_VARIANTS {
            break;
        }
        let cand = edit(source, &[(lo, hi, rep)]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_store_scaled_expr_cast.variants" => {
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
    fn rewrites_struct_vtrans_scaled_sums_combined_and_single() {
        let src = cs(
            "typedef struct {\n\
             \ts16 clipLeft;\n\
             \ts16 clipTop;\n\
             \ts16 vtrans[4];\n\
             } GfxWindow;\n\
             void func_802228FC(GfxWindow *arg0, s32 w, s32 h) {\n\
             \targ0->vtrans[0] = (arg0->clipLeft + (w >> 1)) * 4;\n\
             \targ0->vtrans[1] = ((0xF0 - arg0->clipTop) - (h >> 1)) * 4;\n\
             }\n",
        );
        let res = variants(&src, &cs("func_802228FC"));
        assert_eq!(res.len(), 3);
        assert_eq!(res[0].0, cs(FAMILY));
        let combined = to_string(&res[0].1);
        assert!(combined.contains("arg0->vtrans[0] = (s16)(arg0->clipLeft + (w >> 1)) * 4;"));
        assert!(combined.contains("arg0->vtrans[1] = (s16)((0xF0 - arg0->clipTop) - (h >> 1)) * 4;"));
    }

    #[test]
    fn rewrites_raw_deref_outer_cast_scaled_sum() {
        let src = cs(
            "void f(void *arg0, s32 x0, s32 w) {\n\
             \t*(s16 *)((char *)arg0 + 0x18) = (s16) ((x0 + (w >> 1)) * 4);\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        assert!(to_string(&res[0].1)
            .contains("*(s16 *)((char *)arg0 + 0x18) = (s16)(x0 + (w >> 1)) * 4;"));
    }

    #[test]
    fn skips_already_cast_inner_expression() {
        let src = cs(
            "typedef struct { s16 vtrans[4]; } W;\n\
             void f(W *p, s32 x, s32 w) {\n\
             \tp->vtrans[0] = (s16)(x + (w >> 1)) * 4;\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }
}
