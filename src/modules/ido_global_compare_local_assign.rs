//! Rust-only repair: bind an `extern` scalar global compared directly in conditions (`G == C`)
//! into an inline assignment to a local variable (`(__cmp_global_0 = G) == C`).
//!
//! ```text
//! extern u8 D_8032AA80;                        extern u8 D_8032AA80;
//! s32 f(u8 *arg0) {                            s32 f(u8 *arg0) {
//!     s32 res;                                     s32 res;
//!     ...                                          u8 __cmp_global_0;
//!     if (res == 0 && (D_8032AA80 == 7 || ...)) -> if (res == 0 && ((__cmp_global_0 = D_8032AA80) == 7 || ...))
//!     if (res == 0 && D_8032AA80 == 3)             if (res == 0 && (__cmp_global_0 = D_8032AA80) == 3)
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, `func_802B1884` in Aero Fighters Assault):
//! Hypothesis (unconfirmed in IDO source, which is proprietary): under IDO 7.1 `-O2`, comparing an
//! `extern` global directly (`D_8032AA80 == 7`) treats the load as an expression temporary and
//! allocates sequential `$tN` registers (`$t1`, `$t6`), shifting every later temporary register by
//! one or two. Assigning the global into a declared local (`(__cmp_global_0 = D_8032AA80) == 7`)
//! causes IDO to allocate the load into `$v0` at each comparison site and reserve the local's stack
//! slot, closing a 93-instruction function from score 139 (clean C) / 95 (padded) directly to 0.
use std::collections::HashSet;

use super::csource::find;
use super::declaration_front::declaration_block;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_global_compare_local_assign";
const LIMIT: usize = 8;
const LOCAL_NAME: &str = "__cmp_global_0";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_ident(s: &str) -> bool {
    let bytes = s.as_bytes();
    !bytes.is_empty()
        && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
        && bytes.iter().all(|&b| is_ident_char(b))
}

fn is_int_scalar_type(ty: &str) -> bool {
    matches!(
        ty.trim(),
        "u8" | "s8"
            | "u16"
            | "s16"
            | "u32"
            | "s32"
            | "char"
            | "signed char"
            | "unsigned char"
            | "short"
            | "unsigned short"
            | "int"
            | "unsigned"
            | "unsigned int"
    )
}

/// Collect `extern <scalar_type> <name>;` declarations from the file text.
fn collect_extern_scalars(src: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in src.lines() {
        let t = line.trim();
        let Some(rest) = t.strip_prefix("extern ") else {
            continue;
        };
        let Some(decl) = rest.strip_suffix(';') else {
            continue;
        };
        if decl.contains('(')
            || decl.contains('[')
            || decl.contains('*')
            || decl.contains(',')
            || decl.contains('=')
            || decl.contains("volatile")
        {
            continue;
        }
        let decl = decl.trim();
        let name_start = decl
            .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .map_or(0, |i| i + 1);
        let name = &decl[name_start..];
        let ty = decl[..name_start].trim();
        if is_ident(name) && is_int_scalar_type(ty) && seen.insert(name.to_string()) {
            out.push((ty.to_string(), name.to_string()));
        }
    }
    out
}

/// Find byte offsets in `text` where `ident` is the direct LHS of a comparison operator
/// (`ident ==`, `!=`, `<=`, `>=`, `<`, `>`), not preceded by `=`, `.`, or `->`.
fn find_global_compare_lhs(text: &str, ident: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let nb = ident.as_bytes();
    if nb.is_empty() || nb.len() > bytes.len() {
        return vec![];
    }
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + nb.len() <= bytes.len() {
        if &bytes[i..i + nb.len()] == nb {
            let before_ok = i == 0 || !is_ident_char(bytes[i - 1]);
            let after_idx = i + nb.len();
            let after_ok = after_idx == bytes.len() || !is_ident_char(bytes[after_idx]);
            if before_ok && after_ok {
                // Skip member access (`.ident` or `->ident`) and existing assignment (`= ident`).
                let mut prev = i;
                while prev > 0 && bytes[prev - 1].is_ascii_whitespace() {
                    prev -= 1;
                }
                let preceded_by_bad = if prev > 0 {
                    let b = bytes[prev - 1];
                    b == b'.'
                        || (b == b'>' && prev >= 2 && bytes[prev - 2] == b'-')
                        || (b == b'='
                            && (prev < 2
                                || !matches!(bytes[prev - 2], b'=' | b'!' | b'<' | b'>')))
                } else {
                    false
                };

                if !preceded_by_bad {
                    let mut next = after_idx;
                    while next < bytes.len() && bytes[next].is_ascii_whitespace() {
                        next += 1;
                    }
                    let followed_by_cmp = if next < bytes.len() {
                        match bytes[next] {
                            b'=' | b'!' => bytes.get(next + 1) == Some(&b'='),
                            b'<' => bytes.get(next + 1) != Some(&b'<'),
                            b'>' => bytes.get(next + 1) != Some(&b'>'),
                            _ => false,
                        }
                    } else {
                        false
                    };
                    if followed_by_cmp {
                        out.push(i);
                        i = after_idx;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out
}

fn replace_at_positions(text: &str, positions: &[usize], len: usize, replacement: &str) -> String {
    let mut out = String::with_capacity(text.len() + positions.len() * replacement.len());
    let mut prev = 0usize;
    for &pos in positions {
        out.push_str(&text[prev..pos]);
        out.push_str(replacement);
        prev = pos + len;
    }
    out.push_str(&text[prev..]);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else {
        return vec![];
    };
    let full: String = source.iter().collect();
    let body: String = source[s..e].iter().collect();
    if body.contains(LOCAL_NAME) {
        return vec![];
    }
    let Some((lines, a, b)) = declaration_block(&body) else {
        return vec![];
    };
    let decl_lines = &lines[a..b];
    if decl_lines.is_empty() {
        return vec![];
    }
    let prefix: String = lines[..a].concat();
    let suffix: String = lines[b..].concat();
    let decl_indent: String = decl_lines[0]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();

    let externs = collect_extern_scalars(&full);
    if externs.is_empty() {
        return vec![];
    }

    // Collect globals that are compared in the function body, prioritizing repeated globals first.
    let mut matches: Vec<(String, String, Vec<usize>)> = externs
        .into_iter()
        .filter_map(|(ty, g)| {
            let pos = find_global_compare_lhs(&suffix, &g);
            if pos.is_empty() {
                None
            } else {
                Some((ty, g, pos))
            }
        })
        .collect();
    if matches.is_empty() {
        return vec![];
    }
    matches.sort_by(|a, b| b.2.len().cmp(&a.2.len()));

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push_cand = |new_body: String| {
        if new_body != body && seen.insert(new_body.clone()) && out.len() < LIMIT {
            let mut t: Vec<char> = source[..s].to_vec();
            t.extend(new_body.chars());
            t.extend_from_slice(&source[e..]);
            out.push((cs(FAMILY), t));
        }
    };

    for (ty, g, positions) in &matches {
        let rep = format!("({LOCAL_NAME} = {g})");
        let new_suffix = replace_at_positions(&suffix, positions, g.len(), &rep);

        // 1. Exact declared type at end of declaration block.
        let mut decls_end = decl_lines.to_vec();
        decls_end.push(format!("{decl_indent}{ty} {LOCAL_NAME};\n"));
        push_cand(format!("{prefix}{}{new_suffix}", decls_end.concat()));

        // 2. If narrow type, also try `s32` in case the original local was word-sized.
        if !matches!(ty.as_str(), "s32" | "u32" | "int" | "unsigned" | "unsigned int") {
            let mut decls_s32 = decl_lines.to_vec();
            decls_s32.push(format!("{decl_indent}s32 {LOCAL_NAME};\n"));
            push_cand(format!("{prefix}{}{new_suffix}", decls_s32.concat()));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_global_compare_local_assign.variants" => {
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
    fn binds_repeated_extern_global_comparisons_into_local() {
        let src = "\
extern u8 D_8032AA80;

s32 func_802B1884(u8 *arg0, u8 *arg1) {
    s32 sp54;
    s32 sp50;

    sp54 = 0;
    if (sp54 == 0 && (D_8032AA80 == 7 || *(s32 *)(arg0 + 0x7168) == 5)) {
        sp54 = 1;
    }
    if (sp54 == 0 && D_8032AA80 == 3) {
        sp54 = 5;
    }
    return sp54;
}
";
        let res = variants(&cs(src), &cs("func_802B1884"));
        assert!(!res.is_empty());
        assert!(res.iter().all(|(f, _)| f.iter().collect::<String>() == FAMILY));
        let first: String = res[0].1.iter().collect();
        assert!(first.contains("    u8 __cmp_global_0;\n"));
        assert!(first.contains("((__cmp_global_0 = D_8032AA80) == 7"));
        assert!(first.contains("(__cmp_global_0 = D_8032AA80) == 3"));
    }

    #[test]
    fn ignores_already_bound_or_non_compared_globals() {
        let src = "\
extern u8 D_8032AA80;

s32 f(void) {
    u8 d;
    d = D_8032AA80;
    return d;
}
";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
