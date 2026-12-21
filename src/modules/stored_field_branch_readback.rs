//! Rust-only repair: replace a parameter/local variable in an `if` condition with a struct field
//! it was just stored into.
//!
//! ```text
//! s0->f4C = arg4;
//! if (arg4 == 2 || arg4 == 4) {   ->   s0->f4C = arg4;
//!                                      if (s0->f4C == 2 || s0->f4C == 4) {
//! ```
//!
//! Under IDO (`-O2 -mips2`), reading back `s0->f4C` in the branch condition instead of `arg4`
//! keeps the exact same instructions (uopt forwards the stored register `$v0`), while consuming
//! one additional uopt temporary and rotating IDO's round-robin temporary registers (`$t9..$t5`
//! -> `$t0..$t6`) in the rest of the function.
//!
//! On `aero-fighters-assaul` `func_80289128` (157 insns, `ido-6.0-tables4 -O2 -mips2`), replacing
//! `if (arg4 == 2 || arg4 == 4)` with `if (s0->f4C == 2 || s0->f4C == 4)` immediately after
//! `s0->f4C = arg4;` closed the final 18 register diffs from score 90 to 0 in a single child.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, slice, splice, Edit};
use super::wave3_m_util::strip;
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

type Text = Vec<char>;

const FAMILY: &str = "stored_field_branch_readback";
const LIMIT: usize = 6;
const MAX_GAP_STMTS: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 93,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Replace all standalone occurrences of `ident` in `cond` (not preceded by `.`, `>`, or ident char,
/// and not followed by ident char or `(`) with `replacement`. Returns `None` if no occurrence matched.
fn replace_ident_in_cond(cond: &[char], ident: &str, replacement: &str) -> Option<String> {
    let needle: Vec<char> = ident.chars().collect();
    if needle.is_empty() || cond.len() < needle.len() {
        return None;
    }
    let mut out = String::with_capacity(cond.len() + 16);
    let mut i = 0;
    let mut replaced = 0usize;
    while i < cond.len() {
        if i + needle.len() <= cond.len() && &cond[i..i + needle.len()] == needle.as_slice() {
            let prev = if i > 0 { Some(cond[i - 1]) } else { None };
            let next = cond.get(i + needle.len()).copied();
            let prev_ok = prev.is_none_or(|c| !is_ident_char(c) && c != '.' && c != '>');
            let next_ok = next.is_none_or(|c| !is_ident_char(c) && c != '(');
            if prev_ok && next_ok {
                out.push_str(replacement);
                i += needle.len();
                replaced += 1;
                continue;
            }
        }
        out.push(cond[i]);
        i += 1;
    }
    if replaced > 0 {
        Some(out)
    } else {
        None
    }
}

/// Check that a short gap between `store_end` and `if_start` contains only simple statements
/// (no braces, calls, or writes to `base`, `field_expr`, or `var`).
fn gap_is_safe(gap_clean: &[char], base: &str, var: &str) -> bool {
    if gap_clean.iter().any(|&c| c == '{' || c == '}' || c == ':') {
        return false;
    }
    // Reject any function call in the gap: `ident(`
    if re(r"[A-Za-z_]\w*\s*\(").search(gap_clean, 0).is_some() {
        return false;
    }
    let stmts: Vec<&[char]> = gap_clean
        .split(|&c| c == ';')
        .map(strip)
        .filter(|s| !s.is_empty())
        .collect();
    if stmts.len() > MAX_GAP_STMTS {
        return false;
    }
    // Ensure neither `base` nor `var` is assigned in the gap.
    let assign_base = re(&format!(r"^\s*{base}\s*(?:[+\-*/%&|^]?=|\+\+|--)"));
    let assign_var = re(&format!(r"^\s*{var}\s*(?:[+\-*/%&|^]?=|\+\+|--)"));
    for stmt in stmts {
        if assign_base.search(stmt, 0).is_some() || assign_var.search(stmt, 0).is_some() {
            return false;
        }
    }
    true
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else {
        return vec![];
    };
    let clean = blank(source);
    let store_re = re(r"\b([A-Za-z_]\w*)\s*->\s*([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*;");
    let if_re = re(r"\bif\s*\(");

    let mut edits: Vec<Edit> = vec![];
    for sm in finditer(&store_re, &clean, span.0, span.1) {
        let store_start = sm[0].unwrap();
        let store_end = sm[1].unwrap();
        // Make sure the store is at statement start (preceded by `;`, `{`, `}`, `:` or newline/ws).
        let mut p = store_start;
        while p > span.0 && matches!(clean[p - 1], ' ' | '\t' | '\n' | '\r') {
            p -= 1;
        }
        if p > span.0 && !matches!(clean[p - 1], ';' | '{' | '}' | ':') {
            continue;
        }
        let base = st(slice(source, sm[2].unwrap(), sm[3].unwrap()));
        let field = st(slice(source, sm[4].unwrap(), sm[5].unwrap()));
        let var = st(slice(source, sm[6].unwrap(), sm[7].unwrap()));
        if var == "NULL" || var == "0" || var == base {
            continue;
        }
        let field_expr = format!("{base}->{field}");

        // Look at the next `if (` in the function body.
        let Some(im) = if_re.search(&clean, store_end) else {
            continue;
        };
        let if_start = im[0].unwrap();
        if if_start >= span.1 {
            continue;
        }
        let gap_clean = slice(&clean, store_end, if_start);
        if !gap_is_safe(gap_clean, &base, &var) {
            continue;
        }
        let cond_open = im[1].unwrap() - 1;
        let Some(cond_close) = close(&clean, cond_open, '(', ')') else {
            continue;
        };
        let cond_clean = slice(&clean, cond_open + 1, cond_close - 1);
        // Reject assignments or increments inside the `if` condition.
        if re(r"\+\+|--").search(cond_clean, 0).is_some() {
            continue;
        }
        if re(r"(?<![=!<>+\-*/%&|^])=(?!=)").search(cond_clean, 0).is_some() {
            continue;
        }
        // Only rewrite when the condition actually compares `var` (e.g. `==`, `!=`, `<`, `>`, `<=`, `>=`).
        if re(r"==|!=|<=|>=|<|>").search(cond_clean, 0).is_none() {
            continue;
        }
        let cond_raw = slice(source, cond_open + 1, cond_close - 1);
        let Some(new_cond) = replace_ident_in_cond(cond_raw, &var, &field_expr) else {
            continue;
        };
        edits.push((cond_open + 1, cond_close - 1, cs(&new_cond)));
    }

    if edits.is_empty() {
        return vec![];
    }

    let mut seen: HashSet<Text> = HashSet::new();
    let mut out: Vec<(Text, Text)> = vec![];
    for edit in edits {
        let cand = splice(source.to_vec(), &[edit]);
        if cand != source && seen.insert(cand.clone()) && out.len() < LIMIT {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_field_branch_readback.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(fam, text)| {
                assert_eq!(st(&fam), FAMILY);
                st(&text)
            })
            .collect()
    }

    #[test]
    fn rewrites_if_condition_to_read_back_stored_field() {
        let src = "\
void func_80289128(Obj *s0, s32 arg4) {
    s0->f4C = arg4;
    if (arg4 == 2 || arg4 == 4) {
        uvDobjSetModel(s0->f04, 0x62);
    }
}
";
        let out = run(src, "func_80289128");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("if (s0->f4C == 2 || s0->f4C == 4)"), "{}", out[0]);
    }

    #[test]
    fn allows_intervening_non_call_store() {
        let src = "\
void f(Obj *s0, s32 arg4, f32 arg2) {
    s0->f4C = arg4;
    s0->fC8 = arg2;
    if (arg4 == 2) {
        work(s0);
    }
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("if (s0->f4C == 2)"), "{}", out[0]);
    }

    #[test]
    fn skips_when_call_or_reassignment_intervenes() {
        let src_call = "\
void f(Obj *s0, s32 arg4) {
    s0->f4C = arg4;
    clobber(s0);
    if (arg4 == 2) {
        work(s0);
    }
}
";
        assert!(run(src_call, "f").is_empty());

        let src_assign = "\
void f(Obj *s0, s32 arg4) {
    s0->f4C = arg4;
    arg4 = 3;
    if (arg4 == 2) {
        work(s0);
    }
}
";
        assert!(run(src_assign, "f").is_empty());
    }
}
