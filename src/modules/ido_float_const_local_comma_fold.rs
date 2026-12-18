//! Rust-only repair: fold a single-assignment float-constant local into `(0, K)` (or `(f32)1.0`
//! for `1.0f`) at its uses and delete the local declaration + assignment.
//!
//! Hypothesis (observed on `ido-7.1 -O2 -mips2` and `ido-7.1-ncc -O2 -mips2` without compiler
//! source): every declared scalar local reserves a 4-byte stack-frame home slot under IDO `-O2`,
//! so keeping `f32 k = 255.0f;` or `f32 one = 1.0f;` to prevent constant-folding of
//! `0.125f * 255.0f` / `1.0f * 255.0f` inflates the frame. Substituting `(0, 255.0f)` (and
//! `(f32)1.0` for `1.0f`) removes those frame slots while still preventing compile-time constant
//! folding (`func_8031F81C` under `ido-7.1-ncc`: frame `0x38 -> 0x28`, score 0).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_float_const_local_comma_fold";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 117,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct FloatConstLocal {
    var: String,
    ty: String,
    lit: String,
    is_one: bool,
    removals: Vec<(usize, usize)>,
    after_init: usize,
}

fn line_span_with_newline(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let mut s = start;
    while s > 0 && source[s - 1] != '\n' {
        s -= 1;
    }
    let mut e = end;
    if e < source.len() && source[e] == '\n' {
        e += 1;
    }
    (s, e)
}

fn is_one_literal(lit: &str) -> bool {
    let trimmed = lit.trim().trim_end_matches(['f', 'F']);
    if let Some(rest) = trimmed.strip_prefix("1.") {
        !rest.is_empty() && rest.chars().all(|c| c == '0')
    } else {
        false
    }
}

fn find_float_const_locals(
    source: &[char],
    clean: &[char],
    body_start: usize,
    body_end: usize,
) -> Vec<FloatConstLocal> {
    let body = &clean[body_start..body_end];
    let mut out = Vec::new();
    let mut seen = Vec::new();

    // 1. Declaration with initializer: `f32 k = 255.0f;`
    let decl_init = re(&format!(
        r"(?m)^[ \t]*(?:register[ \t]+)?(f32|float)[ \t]+({IDENT})[ \t]*=[ \t]*(-?[0-9]+\.[0-9]+[fF])[ \t]*;"
    ));
    for m in finditer(&decl_init, body, 0, body.len()) {
        let ty: String = group(body, &m, 1).iter().collect();
        let var: String = group(body, &m, 2).iter().collect();
        let lit: String = group(body, &m, 3).iter().collect();
        let (ms, me) = span(&m, 0);
        if seen.contains(&var) {
            continue;
        }
        seen.push(var.clone());
        let rem = line_span_with_newline(source, body_start + ms, body_start + me);
        out.push(FloatConstLocal {
            var,
            ty,
            is_one: is_one_literal(&lit),
            lit,
            removals: vec![rem],
            after_init: body_start + me,
        });
    }

    // 2. Separate declaration + assignment: `f32 k; ... k = 255.0f;`
    let decl_only = re(&format!(
        r"(?m)^[ \t]*(?:register[ \t]+)?(f32|float)[ \t]+({IDENT})[ \t]*;"
    ));
    for m in finditer(&decl_only, body, 0, body.len()) {
        let ty: String = group(body, &m, 1).iter().collect();
        let var: String = group(body, &m, 2).iter().collect();
        if seen.contains(&var) {
            continue;
        }
        let (ds, de) = span(&m, 0);
        let assign_pat = re(&format!(
            r"(?m)^[ \t]*{var}[ \t]*=[ \t]*(-?[0-9]+\.[0-9]+[fF])[ \t]*;"
        ));
        let assigns = finditer(&assign_pat, body, 0, body.len());
        if assigns.len() != 1 {
            continue;
        }
        let (as_, ae) = span(&assigns[0], 0);
        if as_ < de {
            continue;
        }
        let lit: String = group(body, &assigns[0], 1).iter().collect();
        seen.push(var.clone());
        let rem1 = line_span_with_newline(source, body_start + ds, body_start + de);
        let rem2 = line_span_with_newline(source, body_start + as_, body_start + ae);
        out.push(FloatConstLocal {
            var,
            ty,
            is_one: is_one_literal(&lit),
            lit,
            removals: vec![rem1, rem2],
            after_init: body_start + ae,
        });
    }

    // Keep only locals that are never address-taken, written once, and used in a float multiply.
    out.into_iter()
        .filter(|loc| {
            let addr = re(&format!(r"(?&)\s*{}\b", loc.var));
            if addr.search(body, 0).is_some() {
                return false;
            }
            let any_write = re(&format!(r"\b{}\s*(?:=(?!=)|[+\-*/]=)", loc.var));
            if finditer(&any_write, body, 0, body.len()).len() != 1 {
                return false;
            }
            let mul_use = re(&format!(
                r"(?:\*\s*\b{}\b|\b{}\b\s*\*)",
                loc.var, loc.var
            ));
            mul_use.search(body, loc.after_init - body_start).is_some()
        })
        .collect()
}

fn replacement_for(loc: &FloatConstLocal) -> Vec<char> {
    if loc.is_one {
        cs(&format!("({})1.0", loc.ty))
    } else {
        cs(&format!("(0, {})", loc.lit))
    }
}

fn collect_edits_for(
    loc: &FloatConstLocal,
    clean: &[char],
    body_start: usize,
    body_end: usize,
) -> Vec<(usize, usize, Vec<char>)> {
    let mut edits = Vec::new();
    for &(rs, re_) in &loc.removals {
        edits.push((rs, re_, Vec::new()));
    }
    let body = &clean[body_start..body_end];
    let use_pat = re(&format!(r"\b{}\b", loc.var));
    let repl = replacement_for(loc);
    for m in finditer(&use_pat, body, loc.after_init - body_start, body.len()) {
        let (us, ue) = span(&m, 0);
        let abs_s = body_start + us;
        let abs_e = body_start + ue;
        if loc.removals.iter().any(|&(rs, re_)| abs_s >= rs && abs_e <= re_) {
            continue;
        }
        edits.push((abs_s, abs_e, repl.clone()));
    }
    edits
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body_start = part.opening + 1;
    let body_end = part.end - 1;
    let locals = find_float_const_locals(source, &part.clean, body_start, body_end);
    if locals.is_empty() {
        return vec![];
    }

    let mut out = Vec::new();

    // Combined child when multiple float-constant locals exist (e.g. `k = 255.0f` and `one = 1.0f`).
    if locals.len() >= 2 {
        let mut all_edits = Vec::new();
        for loc in &locals {
            all_edits.extend(collect_edits_for(loc, &part.clean, body_start, body_end));
        }
        all_edits.sort_by_key(|(s, e, _)| (*s, *e));
        out.push((cs(FAMILY), edit(source, &all_edits)));
    }

    // Individual children for each float-constant local.
    for loc in &locals {
        if out.len() == LIMIT {
            break;
        }
        let mut edits = collect_edits_for(loc, &part.clean, body_start, body_end);
        edits.sort_by_key(|(s, e, _)| (*s, *e));
        out.push((cs(FAMILY), edit(source, &edits)));
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_float_const_local_comma_fold.variants" => {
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
    fn folds_k_and_one_locals_together_and_individually() {
        let before = "\
void f(s16 *dst) {
    f32 k;
    f32 one;

    k = 255.0f;
    one = 1.0f;
    dst[0] = (s16)(0.125f * k);
    dst[1] = (s16)(one * k);
}
";
        let expected_both = "\
void f(s16 *dst) {

    dst[0] = (s16)(0.125f * (0, 255.0f));
    dst[1] = (s16)((f32)1.0 * (0, 255.0f));
}
";
        let out = variants(&cs(before), &cs("f"));
        assert_eq!(out.len(), 3);
        assert_eq!(out[0], (cs(FAMILY), cs(expected_both)));
    }

    #[test]
    fn skips_reassigned_or_non_multiplied_local() {
        let reassigned = "\
void f(s16 *dst) {
    f32 k = 255.0f;
    k = 128.0f;
    dst[0] = (s16)(0.125f * k);
}
";
        let no_mul = "\
void f(f32 *dst) {
    f32 k = 255.0f;
    dst[0] = k;
}
";
        assert!(variants(&cs(reassigned), &cs("f")).is_empty());
        assert!(variants(&cs(no_mul), &cs("f")).is_empty());
    }
}
