//! Rust-only repair: collapse a guarded 0/1 boolean return (or ternary 0/1
//! return) into a direct boolean expression return, with both `(u8)(COND)` and
//! narrowed `u8` return-type variants.
//!
//! m2c decompiles IDO `u8 f(void *p) { return p->x > 30.0f; }` into:
//! `s32 v; v = 0; if (p->x > 30.0f) { v = 1; } return v & 0xFF;`
//! Under `ido-5.3 -O2 -mips2`, neither the `if`-guarded form (score 515–770)
//! nor `return (COND) ? 1 : 0;` (score 715) reproduces the `bc1fl` + `andi $t6, $v0, 0xff`
//! delay-slot sequence, whereas `u8 f(...) { return COND; }` and
//! `s32 f(...) { return (u8)(COND); }` both match at score 0 (verified on
//! `func_802FFF38` in `aero-fighters-assaul`).
use std::collections::HashSet;

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guarded_bool_return_compare",
    families: &["guarded_bool_return_compare"],
    needs: &["source", "name"],
    order: 92,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guarded_bool_return_compare";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn condition_end(text: &[char], open_paren: usize) -> Option<usize> {
    if text.get(open_paren) != Some(&'(') {
        return None;
    }
    let mut depth = 0i32;
    for (j, &ch) in text.iter().enumerate().skip(open_paren) {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(j + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim();
        if !(trimmed.starts_with('(') && trimmed.ends_with(')')) {
            return trimmed;
        }
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (idx, ch) in trimmed.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && idx + 1 < trimmed.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            s = &trimmed[1..trimmed.len() - 1];
        } else {
            return trimmed;
        }
    }
}

fn has_side_effects_or_var(cond: &str, var: Option<&str>) -> bool {
    let chars: Vec<char> = cond.chars().collect();
    let side_re = re(r"\+\+|--|[^=!<>]=(?!=)");
    if !finditer(&side_re, &chars, 0, chars.len()).is_empty() {
        return true;
    }
    if let Some(v) = var {
        let var_re = re(&format!(r"(?<![\w.>]){v}\b"));
        if !finditer(&var_re, &chars, 0, chars.len()).is_empty() {
            return true;
        }
    }
    false
}

fn find_dead_local_decl(
    clean: &[char],
    body_start: usize,
    body_end: usize,
    var: &str,
    keep_start: usize,
    keep_end: usize,
) -> Option<(usize, usize, bool)> {
    // Check if `var` is referenced anywhere in the function body outside [keep_start, keep_end)
    // and outside its own declaration line.
    let decl_re = re(&format!(
        r"(?m)^[ \t]*(u8|s8|u16|s16|u32|s32|int|unsigned\s+char)\s+{var}\s*;[ \t]*\n"
    ));
    let mut decls = finditer(&decl_re, clean, body_start, body_end);
    if decls.len() != 1 {
        return None;
    }
    let dm = decls.remove(0);
    let (dstart, dend) = (dm[0]?, dm[1]?);
    if dstart >= keep_start && dend <= keep_end {
        return None;
    }
    let ty = to_string(group(clean, &dm, 1));
    let is_u8 = ty == "u8" || ty.contains("unsigned");

    let use_re = re(&format!(r"(?<![\w.>]){var}\b"));
    for um in finditer(&use_re, clean, body_start, body_end) {
        let (us, ue) = (um[0]?, um[1]?);
        let in_decl = us >= dstart && ue <= dend;
        let in_keep = us >= keep_start && ue <= keep_end;
        if !in_decl && !in_keep {
            return None;
        }
    }
    Some((dstart, dend, is_u8))
}

struct BoolReturnSite {
    span_start: usize,
    span_end: usize,
    indent: String,
    cond: String,
    negated: bool,
    byte_evidence: bool,
    dead_decl: Option<(usize, usize)>,
}

fn find_guarded_sites(
    source: &[char],
    clean: &[char],
    body_start: usize,
    body_end: usize,
) -> Vec<BoolReturnSite> {
    let mut out = vec![];

    // Pattern 1: `[type] v = 0|1; if (COND) { v = 1|0; } return v [& 0xFF | (u8)v];`
    let init_re = re(&format!(
        r"(?m)^(?P<indent>[ \t]*)(?:(?P<decl>u8|s8|u16|s16|u32|s32|int|unsigned\s+char)\s+)?(?P<var>{IDENT})\s*=\s*(?P<a_val>[01])[uUlL]?\s*;[ \t]*\n[ \t]*if\s*(?=\()"
    ));
    for hit in finditer(&init_re, clean, body_start, body_end) {
        let Some(hit_start) = hit[0] else { continue };
        let Some(hit_end) = hit[1] else { continue };
        let indent = to_string(group(clean, &hit, 1));
        let decl_ty = group(clean, &hit, 2);
        let var = to_string(group(clean, &hit, 3));
        let a_val = to_string(group(clean, &hit, 4));
        let want_b = if a_val == "0" { "1" } else { "0" };

        let Some(cend) = condition_end(clean, hit_end) else {
            continue;
        };
        let cond_raw = to_string(&source[hit_end + 1..cend - 1]);
        let cond = strip_outer_parens(&cond_raw).to_string();
        if cond.is_empty() || has_side_effects_or_var(&cond, Some(&var)) {
            continue;
        }

        let tail_re = re(&format!(
            r"\s*(?:\{{\s*{var}\s*=\s*{want_b}[uUlL]?\s*;\s*\}}|{var}\s*=\s*{want_b}[uUlL]?\s*;)\s*return\s+(?P<ret>[^;]+);"
        ));
        let tail_hits = finditer(&tail_re, clean, cend, body_end);
        let Some(tm) = tail_hits.into_iter().next() else {
            continue;
        };
        if tm[0] != Some(cend) {
            continue;
        }
        let Some(span_end) = tm[1] else { continue };
        let ret_raw = to_string(group(clean, &tm, 1));
        let ret = strip_outer_parens(&ret_raw);

        let masked_re = re(&format!(
            r"^(?:\(\s*(?:u8|unsigned\s+char)\s*\)\s*{var}|{var}\s*&\s*(?:0[xX][fF][fF]|255)[uUlL]*)$"
        ));
        let ret_chars: Vec<char> = ret.chars().collect();
        let is_masked = !finditer(&masked_re, &ret_chars, 0, ret_chars.len()).is_empty();
        let is_plain = ret == var;
        if !is_masked && !is_plain {
            continue;
        }

        let mut decl_is_u8 = false;
        let dead_decl = if !decl_ty.is_empty() {
            let ty_s = to_string(decl_ty);
            decl_is_u8 = ty_s == "u8" || ty_s.contains("unsigned");
            // Ensure `var` is not used outside [hit_start, span_end)
            let use_re = re(&format!(r"(?<![\w.>]){var}\b"));
            let outside = finditer(&use_re, clean, body_start, body_end)
                .into_iter()
                .any(|um| {
                    let (us, ue) = (um[0].unwrap_or(0), um[1].unwrap_or(0));
                    !(us >= hit_start && ue <= span_end)
                });
            if outside {
                continue;
            }
            None
        } else {
            match find_dead_local_decl(clean, body_start, body_end, &var, hit_start, span_end) {
                Some((ds, de, is_u8)) => {
                    decl_is_u8 = is_u8;
                    Some((ds, de))
                }
                None => None,
            }
        };

        out.push(BoolReturnSite {
            span_start: hit_start,
            span_end,
            indent,
            cond,
            negated: a_val == "1",
            byte_evidence: is_masked || decl_is_u8,
            dead_decl,
        });
    }

    // Pattern 2: `return ((COND) ? 1 : 0) [& 0xFF];` or `return (COND) ? 1 : 0;`
    let ret_tern_re = re(r"(?m)^(?P<indent>[ \t]*)return\s+(?P<expr>[^;]+);");
    for hit in finditer(&ret_tern_re, clean, body_start, body_end) {
        let (Some(hs), Some(he)) = (hit[0], hit[1]) else {
            continue;
        };
        let indent = to_string(group(clean, &hit, 1));
        let expr_raw = to_string(group(source, &hit, 2));
        let mut expr = strip_outer_parens(&expr_raw);
        let mut byte_evidence = false;
        if let Some((lhs, rhs)) = expr.rsplit_once('&') {
            if !lhs.trim_end().ends_with('&') {
                let r = rhs.trim().trim_end_matches(|c| c == 'u' || c == 'U');
                if r.eq_ignore_ascii_case("0xff") || r == "255" {
                    expr = strip_outer_parens(lhs);
                    byte_evidence = true;
                }
            }
        }
        if let Some(rest) = expr
            .strip_prefix("(u8)")
            .or_else(|| expr.strip_prefix("(unsigned char)"))
        {
            expr = strip_outer_parens(rest);
            byte_evidence = true;
        }
        let Some((lhs_q, rhs_q)) = expr.rsplit_once('?') else {
            continue;
        };
        let Some((t_arm, f_arm)) = rhs_q.split_once(':') else {
            continue;
        };
        let t_s = strip_outer_parens(t_arm).trim_end_matches(|c| c == 'u' || c == 'U');
        let f_s = strip_outer_parens(f_arm).trim_end_matches(|c| c == 'u' || c == 'U');
        let negated = match (t_s, f_s) {
            ("1", "0") => false,
            ("0", "1") => true,
            _ => continue,
        };
        let cond = strip_outer_parens(lhs_q).to_string();
        if cond.is_empty() || has_side_effects_or_var(&cond, None) {
            continue;
        }
        out.push(BoolReturnSite {
            span_start: hs,
            span_end: he,
            indent,
            cond,
            negated,
            byte_evidence,
            dead_decl: None,
        });
    }

    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let fn_name = to_string(name);

    let sig_re = re(&format!(r"\b(s32|u32|int|u8)\s+{fn_name}\s*\("));
    let sig_match = finditer(&sig_re, clean, 0, part.opening)
        .into_iter()
        .next();
    let sig_type_span = sig_match.as_ref().and_then(|m| {
        let ty = to_string(group(clean, m, 1));
        Some((m[2]?, m[3]?, ty))
    });

    let sites = find_guarded_sites(source, clean, part.opening, part.end);
    if sites.is_empty() {
        return vec![];
    }

    let mut seen: HashSet<Vec<char>> = HashSet::new();
    let mut out = vec![];
    let mut push_cand = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for site in sites {
        let expr = if site.negated {
            format!("!({})", site.cond)
        } else {
            site.cond.clone()
        };

        // 1. Narrow return type to `u8` (if currently s32/u32/int) and return `expr` directly.
        if let Some((ts, te, ref ty)) = sig_type_span {
            if ty == "u8" {
                let mut edits = vec![(
                    site.span_start,
                    site.span_end,
                    cs(&format!("{}return {};", site.indent, expr)),
                )];
                if let Some((ds, de)) = site.dead_decl {
                    edits.push((ds, de, vec![]));
                }
                push_cand(edit(source, &edits));
            } else if site.byte_evidence || ty == "s32" || ty == "u32" || ty == "int" {
                let mut edits = vec![
                    (ts, te, cs("u8")),
                    (
                        site.span_start,
                        site.span_end,
                        cs(&format!("{}return {};", site.indent, expr)),
                    ),
                ];
                if let Some((ds, de)) = site.dead_decl {
                    edits.push((ds, de, vec![]));
                }
                push_cand(edit(source, &edits));
            }
        }

        // 2. Keep signature, return `(u8)(expr);` when byte evidence is present.
        if site.byte_evidence {
            let mut edits = vec![(
                site.span_start,
                site.span_end,
                cs(&format!("{}return (u8)({});", site.indent, expr)),
            )];
            if let Some((ds, de)) = site.dead_decl {
                edits.push((ds, de, vec![]));
            }
            push_cand(edit(source, &edits));
        } else {
            // 3. Keep signature, return `expr;` directly.
            let mut edits = vec![(
                site.span_start,
                site.span_end,
                cs(&format!("{}return {};", site.indent, expr)),
            )];
            if let Some((ds, de)) = site.dead_decl {
                edits.push((ds, de, vec![]));
            }
            push_cand(edit(source, &edits));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_bool_return_compare.variants" => {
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
    fn collapses_m2c_guarded_byte_bool_return() {
        let src = cs(
            "s32 func_802FFF38(void *arg0) {\n\
                 s32 var_v0;\n\
                 \n\
                 var_v0 = 0;\n\
                 if (M2C_FIELD(arg0, f32 *, 0x368) > 30.0f) {\n\
                     var_v0 = 1;\n\
                 }\n\
                 return var_v0 & 0xFF;\n\
             }\n",
        );
        let res = variants(&src, &cs("func_802FFF38"));
        assert_eq!(res.len(), 2);
        let c0 = to_string(&res[0].1);
        let c1 = to_string(&res[1].1);
        assert!(c0.contains("u8 func_802FFF38(void *arg0)"));
        assert!(c0.contains("return M2C_FIELD(arg0, f32 *, 0x368) > 30.0f;"));
        assert!(!c0.contains("var_v0"));
        assert!(c1.contains("s32 func_802FFF38(void *arg0)"));
        assert!(c1.contains("return (u8)(M2C_FIELD(arg0, f32 *, 0x368) > 30.0f);"));
        assert!(!c1.contains("var_v0"));
    }

    #[test]
    fn collapses_inverted_and_ternary_bool_returns() {
        let inv = cs(
            "s32 check_inv(f32 x) {\n\
                 u8 flag = 1;\n\
                 if (x > 30.0f) flag = 0;\n\
                 return flag;\n\
             }\n",
        );
        let res = variants(&inv, &cs("check_inv"));
        assert_eq!(res.len(), 2);
        assert!(to_string(&res[0].1).contains("return !(x > 30.0f);"));
        assert!(to_string(&res[1].1).contains("return (u8)(!(x > 30.0f));"));

        let tern = cs(
            "s32 check_tern(f32 x) {\n\
                 return ((x > 30.0f) ? 1 : 0) & 0xFF;\n\
             }\n",
        );
        let tres = variants(&tern, &cs("check_tern"));
        assert_eq!(tres.len(), 2);
        assert!(to_string(&tres[0].1).contains("u8 check_tern(f32 x)"));
        assert!(to_string(&tres[0].1).contains("return x > 30.0f;"));
        assert!(to_string(&tres[1].1).contains("return (u8)(x > 30.0f);"));
    }

    #[test]
    fn skips_when_local_used_elsewhere_or_cond_has_side_effects() {
        let side = cs(
            "s32 f(s32 *p) {\n\
                 s32 v = 0;\n\
                 if ((*p)++ > 0) v = 1;\n\
                 return v & 0xFF;\n\
             }\n",
        );
        assert!(variants(&side, &cs("f")).is_empty());

        let extra = cs(
            "s32 g(s32 x) {\n\
                 s32 v = 0;\n\
                 if (x > 0) v = 1;\n\
                 if (x < 0) return v;\n\
                 return v & 0xFF;\n\
             }\n",
        );
        assert!(variants(&extra, &cs("g")).is_empty());
    }
}
