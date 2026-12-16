//! Rust-only repair: unchain a parenthesized/plain chained constant store (`LHS1 = (LHS2 = K);`)
//! inside a same-line store run and hoist the resulting pair before earlier independent stores on
//! the same line (optionally dropping `argN_in = 0` parameter-copy scaffolding in the same step).
//!
//! Why (IDO 7.1 `-O2 -mips2 -G 0`, `func_8031D1F0` in an N64 flight-combat game, score 45 -> 0):
//! Hypothesis (unconfirmed in proprietary IDO source): under IDO 7.1 `-O2`, a repeated constant
//! written as two separate stores (`*(s16 *)(p + 0x98) = 0x20; *(s16 *)(p + 0x9A) = 0x20;`) is
//! allocated from the CSE register pool (`$v0`, `$v1`, ...) in source order, while stores on the
//! same source line are scheduled in reverse order. When an earlier search left
//! `*(s16 *)(p + 0x9A) = (*(u16 *)(p + 0x98) = 0x20);` at the end of a same-line store run (with
//! `arg0 = arg0_in; arg0_in = 0;` scaffolding to shift `$v0 -> $v1`), `0x20` landed in `$t0`
//! instead of `$v0` and shifted the three following `mfc1` temporaries by one register (`$t0/$t2/$t4`
//! -> `$t2/$t4/$t6`). Neither `chained_assignment_split` (single-statement lines only) nor
//! `same_line_run_offset_layout` (rejects chained `=` and mixed-type lines) could leave that local
//! minimum, and dropping the `arg0_in` scaffold or unchaining alone each regressed or stalled.
use std::collections::HashSet;

use super::aero_text::text;
use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "same_line_chained_const_store_lift";
const MAX_CHILDREN: usize = 32;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 182,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn statements(body: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in body.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' | '}' | '"' | '\'' => return None,
            _ => {}
        }
        if depth < 0 {
            return None;
        }
        cur.push(c);
        if c == ';' && depth == 0 {
            out.push(cur.trim().to_string());
            cur.clear();
        }
    }
    if !cur.trim().is_empty() || depth != 0 {
        return None;
    }
    Some(out)
}

fn split_plain_assign(expr: &str) -> Option<(&str, &str)> {
    let bytes = expr.as_bytes();
    let mut depth = 0i32;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { bytes[i - 1] } else { b' ' };
                let next = bytes.get(i + 1).copied().unwrap_or(b' ');
                if next == b'=' || b"=<>!+-*/%&|^".contains(&prev) {
                    return None;
                }
                let lhs = expr[..i].trim();
                let rhs = expr[i + 1..].trim();
                if lhs.is_empty() || rhs.is_empty() {
                    return None;
                }
                return Some((lhs, rhs));
            }
            _ => {}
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
        for (i, c) in t.char_indices() {
            match c {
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

fn is_numeric_literal(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return false;
    }
    let body = t.strip_prefix('-').unwrap_or(t);
    if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        let hex = hex.trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
        return !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit());
    }
    let dec = body.trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L' | 'f' | 'F'));
    !dec.is_empty()
        && dec.chars().all(|c| c.is_ascii_digit() || c == '.')
        && dec.chars().any(|c| c.is_ascii_digit())
}

fn looks_like_call(s: &str) -> bool {
    let b = s.as_bytes();
    (1..b.len()).any(|i| b[i] == b'(' && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_'))
}

fn has_side_effects(s: &str) -> bool {
    s.contains("++") || s.contains("--") || looks_like_call(s)
}

/// If `stmt` is `LHS1 = (LHS2 = CONST);` or `LHS1 = LHS2 = CONST;`, return `(lhs1, lhs2, konst)`.
fn parse_chained_const_store(stmt: &str) -> Option<(String, String, String)> {
    let body = stmt.trim().strip_suffix(';')?;
    if body.contains("//") || body.contains("/*") {
        return None;
    }
    let (lhs1, rhs1) = split_plain_assign(body)?;
    let inner = strip_outer_parens(rhs1);
    let (lhs2, rhs2) = split_plain_assign(inner)?;
    if rhs2.contains('=') || !is_numeric_literal(rhs2) {
        return None;
    }
    if has_side_effects(lhs1) || has_side_effects(lhs2) {
        return None;
    }
    Some((lhs1.to_string(), lhs2.to_string(), rhs2.to_string()))
}

/// If `lhs1` casts to e.g. `s16 *` and `lhs2` casts to `u16 *` (opposite signedness of same width),
/// return `lhs2` with its cast signedness aligned to `lhs1`.
fn align_signedness_cast(lhs1: &str, lhs2: &str) -> Option<String> {
    const PAIRS: &[(&str, &str)] = &[
        ("s8", "u8"),
        ("u8", "s8"),
        ("s16", "u16"),
        ("u16", "s16"),
        ("s32", "u32"),
        ("u32", "s32"),
    ];
    for &(want, have) in PAIRS {
        let want_cast = format!("({want} *)");
        let have_cast = format!("({have} *)");
        if lhs1.contains(&want_cast) && lhs2.contains(&have_cast) {
            return Some(lhs2.replacen(&have_cast, &want_cast, 1));
        }
    }
    None
}

fn statement_lvalue_base(stmt: &str) -> Option<String> {
    let body = stmt.trim().strip_suffix(';')?;
    let (lhs, rhs) = split_plain_assign(body)?;
    if has_side_effects(lhs) || has_side_effects(rhs) {
        return None;
    }
    Some(lhs.chars().filter(|c| !c.is_whitespace()).collect())
}

fn push_candidate(
    source: &[char],
    new_lines: Vec<String>,
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<Vec<char>>,
) {
    if out.len() >= MAX_CHILDREN {
        return;
    }
    let cand: Vec<char> = new_lines.join("\n").chars().collect();
    if cand != source && seen.insert(cand.clone()) {
        out.push((cs(FAMILY), cand));
    }
}

fn generate_for_source(source: &[char], name: &[char], out: &mut Vec<(Vec<char>, Vec<char>)>, seen: &mut HashSet<Vec<char>>) {
    let Some((fn_start, fn_end)) = find(source, name) else {
        return;
    };
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split('\n').collect();

    // Map byte offsets of each line to identify lines within the target function.
    let fn_byte_start: usize = source[..fn_start].iter().map(|c| c.len_utf8()).sum();
    let fn_byte_end: usize = source[..fn_end].iter().map(|c| c.len_utf8()).sum();
    let mut line_starts = Vec::with_capacity(lines.len());
    let mut off = 0usize;
    for l in &lines {
        line_starts.push(off);
        off += l.len() + 1;
    }

    for (line_idx, &line) in lines.iter().enumerate() {
        let lb = line_starts[line_idx];
        if lb < fn_byte_start || lb >= fn_byte_end {
            continue;
        }
        let body = line.trim_end();
        let trimmed = body.trim_start();
        let indent = &body[..body.len() - trimmed.len()];
        if indent.is_empty() || trimmed.contains("//") || trimmed.contains("/*") {
            continue;
        }
        let Some(stmts) = statements(trimmed) else {
            continue;
        };
        if stmts.len() < 2 {
            continue;
        }

        for (chain_idx, stmt) in stmts.iter().enumerate() {
            let Some((lhs1, lhs2, konst)) = parse_chained_const_store(stmt) else {
                continue;
            };
            let mut pairs: Vec<(String, String)> = Vec::new();
            if let Some(aligned) = align_signedness_cast(&lhs1, &lhs2) {
                pairs.push((format!("{aligned} = {konst};"), format!("{lhs1} = {konst};")));
            }
            pairs.push((format!("{lhs2} = {konst};"), format!("{lhs1} = {konst};")));

            let chain_lvals: HashSet<String> = [
                lhs1.chars().filter(|c| !c.is_whitespace()).collect::<String>(),
                lhs2.chars().filter(|c| !c.is_whitespace()).collect::<String>(),
            ]
            .into_iter()
            .collect();

            // Determine how far left we can safely hoist across independent statements on the same line.
            let mut earliest_pos = chain_idx;
            while earliest_pos > 0 {
                let prev = &stmts[earliest_pos - 1];
                let Some(prev_lhs) = statement_lvalue_base(prev) else {
                    break;
                };
                if chain_lvals.contains(&prev_lhs) {
                    break;
                }
                earliest_pos -= 1;
            }

            for (s_first, s_second) in &pairs {
                // 1. Try hoisting the unchained pair to each earlier position on the same line
                //    (earliest_pos..=chain_idx), both keeping the whole line together and splitting
                //    any leading prefix before the insertion point onto separate lines.
                for insert_pos in earliest_pos..=chain_idx {
                    if out.len() >= MAX_CHILDREN {
                        return;
                    }
                    let mut reordered: Vec<String> = Vec::with_capacity(stmts.len() + 1);
                    for (k, s) in stmts.iter().enumerate() {
                        if k == insert_pos {
                            reordered.push(s_first.clone());
                            reordered.push(s_second.clone());
                        }
                        if k != chain_idx {
                            reordered.push(s.clone());
                        }
                    }
                    let joined = format!("{indent}{}", reordered.join(" "));
                    let mut new_lines: Vec<String> = lines[..line_idx].iter().map(|s| s.to_string()).collect();
                    new_lines.push(joined);
                    new_lines.extend(lines[line_idx + 1..].iter().map(|s| s.to_string()));
                    push_candidate(source, new_lines, out, seen);

                    // Also emit variant where statements before `insert_pos` are on separate lines
                    // and the remaining constant-store group stays on one line.
                    if insert_pos > 0 {
                        let mut new_lines: Vec<String> = lines[..line_idx].iter().map(|s| s.to_string()).collect();
                        for lead in &reordered[..insert_pos] {
                            new_lines.push(format!("{indent}{lead}"));
                        }
                        new_lines.push(format!("{indent}{}", reordered[insert_pos..].join(" ")));
                        new_lines.extend(lines[line_idx + 1..].iter().map(|s| s.to_string()));
                        push_candidate(source, new_lines, out, seen);
                    }
                }
            }
        }
    }
}

/// Drop `T argN; ... argN = argN_in; argN_in = 0;` parameter-copy scaffolding, handling both
/// K&R (`void f(void *arg0_in) {`) and Allman (`void f(void *arg0_in)\n{`) brace styles.
fn drop_param_in_scaffold(source: &[char], name: &[char]) -> Vec<Vec<char>> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let head_start = clean[..part.opening]
        .iter()
        .rposition(|&c| c == '(')
        .unwrap_or(0);
    let mut out = vec![];
    for m in finditer(&re(r"\b(arg\d+)_in\b"), clean, head_start, part.opening) {
        let base = text(clean, m[2].unwrap(), m[3].unwrap());
        let copy = re(&format!(
            r"[ \t]*arg{n}\s*=\s*{b}_in\s*;[ \t]*\n[ \t]*{b}_in\s*=\s*0\s*;[ \t]*\n?",
            n = &base[3..],
            b = base
        ));
        let Some(c) = finditer(&copy, clean, part.opening, part.end).first().cloned() else {
            continue;
        };
        let local = re(&format!(r"[ \t]*[A-Za-z_][\w \t]*\*?[ \t]*{b}\s*;[ \t]*\n?", b = base));
        let Some(l) = finditer(&local, clean, part.opening, c[0].unwrap()).first().cloned() else {
            continue;
        };
        let others = finditer(&re(&format!(r"\b{base}_in\b")), clean, part.opening, part.end);
        if others.len() != 2 {
            continue;
        }
        let edits = vec![
            (m[0].unwrap(), m[1].unwrap(), cs(&base)),
            (l[0].unwrap(), l[1].unwrap(), vec![]),
            (c[0].unwrap(), c[1].unwrap(), vec![]),
        ];
        out.push(edit(source, &edits));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: HashSet<Vec<char>> = HashSet::new();

    // First, if the function carries `argN_in = 0` parameter-copy scaffolding, try the combined
    // rewrite on the scaffold-dropped source first (dropping the scaffold alone often regresses
    // when the chained store is still at the tail of the line).
    for stripped in drop_param_in_scaffold(source, name) {
        generate_for_source(&stripped, name, &mut out, &mut seen);
    }
    // Also generate directly on the original source (when no scaffold is present or scaffold helps).
    generate_for_source(source, name, &mut out, &mut seen);

    out.truncate(MAX_CHILDREN);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "same_line_chained_const_store_lift.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str, func: &str) -> Vec<String> {
        variants(&cs(src), &cs(func))
            .into_iter()
            .map(|(_, c)| c.into_iter().collect())
            .collect()
    }

    #[test]
    fn unchains_hoists_and_drops_param_in_scaffold() {
        let src = "\
extern f32 D_803477D0;
void func_8031D1F0(void *arg0_in)
{
  void *arg0;
  f32 c50 = 50.0f;
  arg0 = arg0_in;
  arg0_in = 0;
 *((s16 *) (((char *) arg0) + 0)) = 0xF; *((f32 *) (((char *) arg0) + 0x64)) = D_803477D0; *((s16 *) (((char *) arg0) + 0xA4)) = 1; *((s16 *) (((char *) arg0) + 0x9C)) = 0x18D; *((s16 *) (((char *) arg0) + 0xA6)) = 0xC; *((s16 *) (((char *) arg0) + 0x9A)) = (*((u16 *) (((char *) arg0) + 0x98)) = 0x20);
  *((f32 *) (((char *) arg0) + 0x4C)) = c50;
}
";
        let out = kids(src, "func_8031D1F0");
        assert!(
            out.iter().any(|c| {
                c.contains("void func_8031D1F0(void *arg0)")
                    && !c.contains("arg0_in")
                    && c.contains(
                        " *((s16 *) (((char *) arg0) + 0x98)) = 0x20; *((s16 *) (((char *) arg0) + 0x9A)) = 0x20; *((s16 *) (((char *) arg0) + 0xA4)) = 1; *((s16 *) (((char *) arg0) + 0x9C)) = 0x18D; *((s16 *) (((char *) arg0) + 0xA6)) = 0xC;",
                    )
            }),
            "expected combined scaffold-drop + unchained hoisted pair; got:\n{}",
            out.join("\n---\n")
        );
    }

    #[test]
    fn unchains_without_scaffold_too() {
        let src = "\
void f(void *p) {
  *(s16 *)((char *)p + 0xA4) = 1; *(s16 *)((char *)p + 0x9A) = (*(u16 *)((char *)p + 0x98) = 0x20);
}
";
        let out = kids(src, "f");
        assert!(
            out.iter().any(|c| c.contains(
                "  *(s16 *)((char *)p + 0x98) = 0x20; *(s16 *)((char *)p + 0x9A) = 0x20; *(s16 *)((char *)p + 0xA4) = 1;"
            )),
            "got:\n{}",
            out.join("\n---\n")
        );
    }

    #[test]
    fn skips_single_statement_lines_and_calls() {
        let single = "void f(s16 *p) {\n  p[1] = (p[0] = 0x20);\n}\n";
        assert!(kids(single, "f").is_empty());

        let with_call = "void f(s16 *p) {\n  p[2] = g(); p[1] = (p[0] = g());\n}\n";
        assert!(kids(with_call, "f").is_empty());
    }
}
