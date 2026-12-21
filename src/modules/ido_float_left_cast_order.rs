//! Preserve IDO `-O2` float operand order and register allocation in affine /
//! lerp-style expressions via explicit same-type `(f32)` casts on simple left
//! operands (`A + B * (...)` -> `(f32) A + (f32) B * (...)`) and negated-left
//! form for trailing subtractions (`(B * (...)) - A` -> `-A + B * (...)`).
//!
//! Hypothesis (observed on `ido-7.1 -O2 -mips2` and `ido-5.3 -O2 -mips2`
//! without compiler source):
//! - In `A + B * (C - A)`, IDO evaluates the more complex right-hand tree first
//!   and commutes `B * (C - A)` to `(C - A) * B` and `A + (...)` to `(...) + A`.
//!   Adding explicit same-type casts `(f32) A` and `(f32) B` on the left
//!   operands prevents that commutation, keeping `mul.s B, sub` and
//!   `add.s A, mul` (25 -> 0 on `aero-fighters-assaul/func_803003A4`).
//! - In `return (B * (A - C)) - A;`, rewriting to `return -A + B * (A - C);`
//!   loads `A` first and keeps `B` on the left of `mul.s` (45 -> 25 on the same
//!   function, and 45 -> 0 combined with the same-type cast edit).

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_float_left_cast_order";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 116,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

fn collect_float_idents(clean: &[char], body_end: usize) -> Vec<(String, String)> {
    let prefix = &clean[..body_end];
    let mut out: Vec<(String, String)> = Vec::new();
    let decl_re = re(&format!(
        r"(?:\bextern\s+|\bstatic\s+|\bregister\s+|\bconst\s+|\bvolatile\s+)*\b(f32|float)\s+({IDENT})\b(?!\s*[\[\(])"
    ));
    for m in finditer(&decl_re, prefix, 0, prefix.len()) {
        let ty: String = group(prefix, &m, 1).iter().collect();
        let ident: String = group(prefix, &m, 2).iter().collect();
        if !out.iter().any(|(n, _)| n == &ident) {
            out.push((ident, ty));
        }
    }
    out
}

fn float_type_of<'a>(idents: &'a [(String, String)], name: &str) -> Option<&'a str> {
    idents
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, ty)| ty.as_str())
}

fn balanced_paren_end(chars: &[char], open_idx: usize) -> Option<usize> {
    if chars.get(open_idx) != Some(&'(') {
        return None;
    }
    let mut depth = 0usize;
    for (idx, &ch) in chars[open_idx..].iter().enumerate() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open_idx + idx + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn is_already_cast_before(body: &[char], pos: usize) -> bool {
    let before: String = body[..pos].iter().collect();
    let trimmed = before.trim_end();
    trimmed.ends_with("(f32)") || trimmed.ends_with("(float)")
}

fn push_unique(out: &mut Vec<(Vec<char>, Vec<char>)>, cand: Vec<char>, source: &[char]) {
    if cand != source && !out.iter().any(|(_, existing)| existing == &cand) {
        out.push((cs(FAMILY), cand));
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body_start = part.opening + 1;
    let body_end = part.end - 1;
    let body = &part.clean[body_start..body_end];
    let float_idents = collect_float_idents(&part.clean, part.end);
    if float_idents.is_empty() {
        return vec![];
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut cast_edits: Vec<(usize, usize, Vec<char>)> = Vec::new();
    let mut neg_edits: Vec<(usize, usize, Vec<char>)> = Vec::new();

    // 1. Match `A + B * (` or `A + (B * (` where A and B are float identifiers
    //    and neither is already cast.
    let add_mul_re = re(&format!(
        r"\b({IDENT})\s*\+\s*(\(\s*)?({IDENT})\s*\*\s*\("
    ));
    for m in finditer(&add_mul_re, body, 0, body.len()) {
        let (a_s, a_e) = span(&m, 1);
        let (b_s, b_e) = span(&m, 3);
        let a_name: String = body[a_s..a_e].iter().collect();
        let b_name: String = body[b_s..b_e].iter().collect();
        let (Some(a_ty), Some(b_ty)) = (
            float_type_of(&float_idents, &a_name),
            float_type_of(&float_idents, &b_name),
        ) else {
            continue;
        };
        if is_already_cast_before(body, a_s) || is_already_cast_before(body, b_s) {
            continue;
        }
        // Check that `A` is not immediately preceded by `.`, `->`, unary `-`, or `*`/`/`.
        let prev_non_ws = body[..a_s].iter().rev().find(|c| !c.is_whitespace()).copied();
        if matches!(prev_non_ws, Some('.' | '>' | '-' | '*' | '/')) {
            continue;
        }
        let open_paren = m[1].unwrap_or(0).saturating_sub(1);
        if balanced_paren_end(body, open_paren).is_none() {
            continue;
        }
        let e1 = (body_start + a_s, body_start + a_e, cs(&format!("({a_ty}) {a_name}")));
        let e2 = (body_start + b_s, body_start + b_e, cs(&format!("({b_ty}) {b_name}")));
        push_unique(&mut out, edit(source, &[e1.clone(), e2.clone()]), source);
        cast_edits.push(e1);
        cast_edits.push(e2);
        if out.len() >= LIMIT {
            return out;
        }
    }

    // 2. Match `return (B * (...)) - A;` or `return B * (...) - A;` where A, B are float idents
    //    -> `return -A + B * (...);`.
    let ret_mul_re = re(&format!(
        r"\breturn\s+(\(\s*)?({IDENT})\s*\*\s*\("
    ));
    for m in finditer(&ret_mul_re, body, 0, body.len()) {
        let (m_s, m_e) = span(&m, 0);
        let has_outer_paren = m[2].is_some();
        let (b_s, b_e) = span(&m, 2);
        let b_name: String = body[b_s..b_e].iter().collect();
        if float_type_of(&float_idents, &b_name).is_none() {
            continue;
        }
        let inner_open = m_e - 1;
        let Some(inner_close) = balanced_paren_end(body, inner_open) else {
            continue;
        };
        let mut cursor = inner_close;
        while cursor < body.len() && body[cursor].is_whitespace() {
            cursor += 1;
        }
        if has_outer_paren {
            if body.get(cursor) != Some(&')') {
                continue;
            }
            cursor += 1;
            while cursor < body.len() && body[cursor].is_whitespace() {
                cursor += 1;
            }
        }
        if body.get(cursor) != Some(&'-') {
            continue;
        }
        cursor += 1;
        while cursor < body.len() && body[cursor].is_whitespace() {
            cursor += 1;
        }
        let tail_re = re(&format!(r"({IDENT})\s*;"));
        let Some(tm) = tail_re.search(body, cursor) else {
            continue;
        };
        if tm[0] != Some(cursor) {
            continue;
        }
        let (a_s, a_e) = span(&tm, 1);
        let a_name: String = body[a_s..a_e].iter().collect();
        if float_type_of(&float_idents, &a_name).is_none() {
            continue;
        }
        let stmt_end = tm[1].unwrap();
        let inner_expr: String = body[inner_open..inner_close].iter().collect();
        let replacement = cs(&format!("return -{a_name} + {b_name} * {inner_expr};"));
        let e = (body_start + m_s, body_start + stmt_end, replacement);
        push_unique(&mut out, edit(source, &[e.clone()]), source);
        neg_edits.push(e);
        if out.len() >= LIMIT {
            return out;
        }
    }

    // 3. Combined child when both patterns occur in the same function (disjoint spans).
    if !cast_edits.is_empty() && !neg_edits.is_empty() && out.len() < LIMIT {
        let mut combined = Vec::with_capacity(cast_edits.len() + neg_edits.len());
        combined.extend(cast_edits);
        combined.extend(neg_edits);
        combined.sort_by_key(|(s, _, _)| *s);
        let disjoint = combined.windows(2).all(|w| w[0].1 <= w[1].0);
        if disjoint {
            push_unique(&mut out, edit(source, &combined), source);
        }
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_float_left_cast_order.variants" => {
            let out = variants(&text(args[0]), &text(args[1]));
            Some(list(&out, |(family, source)| {
                tuple(&[s(family), s(source)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn casts_left_float_operands_and_rewrites_negated_return_combined() {
        let before = "\
extern u8 D_80329360;
extern f32 D_80348244;
extern f32 D_80348248;
extern f32 D_8034824C;

f32 func_803003A4(f32 arg0) {
    if (D_80329360 != 0) {
        return (D_80348244 * (D_80348248 - D_8034824C)) - D_80348248;
    }
    return D_80348248 + (D_80348244 * (D_8034824C - D_80348248));
}
";
        let expected_combined = "\
extern u8 D_80329360;
extern f32 D_80348244;
extern f32 D_80348248;
extern f32 D_8034824C;

f32 func_803003A4(f32 arg0) {
    if (D_80329360 != 0) {
        return -D_80348248 + D_80348244 * (D_80348248 - D_8034824C);
    }
    return (f32) D_80348248 + ((f32) D_80348244 * (D_8034824C - D_80348248));
}
";
        let out = variants(&cs(before), &cs("func_803003A4"));
        assert!(
            out.contains(&(cs(FAMILY), cs(expected_combined))),
            "expected combined variant in {:#?}",
            out.iter()
                .map(|(_, s)| s.iter().collect::<String>())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn ignores_non_float_or_already_cast_operands() {
        let int_src = "\
extern s32 a;
extern s32 b;
extern s32 c;
s32 f(void) {
    return a + b * (c - a);
}
";
        let already_cast = "\
extern f32 a;
extern f32 b;
extern f32 c;
f32 f(void) {
    return (f32) a + (f32) b * (c - a);
}
";
        assert!(variants(&cs(int_src), &cs("f")).is_empty());
        assert!(variants(&cs(already_cast), &cs("f")).is_empty());
    }
}
