//! Rewrite float multiplication by `2.0f` (`x * 2.0f`, `2.0f * x`, `x *= 2.0f`)
//! to integer `2` (`x * 2`, `2 * x`, `x *= 2`) so IDO `-O2` emits `mul.s` with
//! `0x40000000` instead of strength-reducing `x * 2.0f` to `add.s x, x`.
//!
//! Hypothesis (observed on `ido-7.1 -O2 -mips2` without compiler source):
//! - IDO `-O2` folds `f32_expr * 2.0f` (and `2.0f * f32_expr`) into
//!   `add.s dst, reg, reg`, whereas multiplying by an integer literal `2`
//!   (implicitly converted to `f32`) emits `lui $at, 0x4000; mtc1 $at, $fT;
//!   mul.s dst, reg, $fT`.
//! - m2c always decompiles `mul.s` by `0x40000000` as `* 2.0f`, so functions
//!   that originally wrote `* 2` compile to `add.s` until rewritten back to `* 2`
//!   (419 -> 14 on `aero-fighters-assaul/func_802BCC34`).

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_float_mul_two_int";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 117,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

fn is_ident_or_num_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '.'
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

    let mut edits: Vec<(usize, usize, Vec<char>)> = Vec::new();

    // 1. Right-hand `* 2.0f` / `*= 2.0f` (also `2.f`, `2.00f`, `2.0F`).
    let rhs_re = re(r"(?:\*=|\*)\s*(2\.0*[fF])\b");
    for m in finditer(&rhs_re, body, 0, body.len()) {
        let (lit_s, lit_e) = span(&m, 1);
        let abs_s = body_start + lit_s;
        let abs_e = body_start + lit_e;
        if !edits.iter().any(|(s, e, _)| *s == abs_s && *e == abs_e) {
            edits.push((abs_s, abs_e, cs("2")));
        }
    }

    // 2. Left-hand `2.0f * expr` (not `12.0f *`, not `2.0f *=`).
    let lhs_re = re(r"(2\.0*[fF])\s*\*(?!=)");
    for m in finditer(&lhs_re, body, 0, body.len()) {
        let (lit_s, lit_e) = span(&m, 1);
        if lit_s > 0 && is_ident_or_num_char(body[lit_s - 1]) {
            continue;
        }
        let abs_s = body_start + lit_s;
        let abs_e = body_start + lit_e;
        if !edits.iter().any(|(s, e, _)| *s == abs_s && *e == abs_e) {
            edits.push((abs_s, abs_e, cs("2")));
        }
    }

    if edits.is_empty() {
        return vec![];
    }

    edits.sort_by_key(|(s, _, _)| *s);

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();

    // If there are multiple sites, offer the combined all-sites rewrite first
    // (if disjoint), then individual single-site rewrites up to LIMIT.
    if edits.len() > 1 && edits.windows(2).all(|w| w[0].1 <= w[1].0) {
        push_unique(&mut out, edit(source, &edits), source);
    }

    for e in &edits {
        if out.len() >= LIMIT {
            break;
        }
        push_unique(&mut out, edit(source, std::slice::from_ref(e)), source);
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_float_mul_two_int.variants" => {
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
    fn rewrites_rhs_and_lhs_mul_two_float_literals() {
        let before = "\
f32 getVal(void *);
void sink(void *, f32);

void func_802BCC34(void *arg0, f32 x) {
    sink(arg0, getVal(arg0) * 2.0f);
    x *= 2.0f;
    sink(arg0, 2.0F * x);
}
";
        let out = variants(&cs(before), &cs("func_802BCC34"));
        let rendered: Vec<String> = out
            .iter()
            .map(|(fam, src)| {
                assert_eq!(fam, &cs(FAMILY));
                src.iter().collect()
            })
            .collect();
        let expected_all = "\
f32 getVal(void *);
void sink(void *, f32);

void func_802BCC34(void *arg0, f32 x) {
    sink(arg0, getVal(arg0) * 2);
    x *= 2;
    sink(arg0, 2 * x);
}
";
        assert!(
            rendered.contains(&expected_all.to_string()),
            "expected combined variant in {rendered:#?}"
        );
        assert!(
            rendered.iter().any(|s| s.contains("getVal(arg0) * 2)")
                && s.contains("x *= 2.0f;")),
            "expected single-site variant in {rendered:#?}"
        );
    }

    #[test]
    fn ignores_non_two_or_non_mul_or_comments() {
        let src = "\
void f(f32 x) {
    /* x * 2.0f */
    x = x + 2.0f;
    x = x * 2.5f;
    x = x * 12.0f;
    x = 12.0f * x;
    x = x * 2;
}
";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
