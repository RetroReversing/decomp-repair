//! Rust-only repair: inline branch-local `f32` temporaries back into pointer-offset stores,
//! restore ascending offset order on independent same-base stores within each arm, and flip
//! small non-negative constant `s8 *` stores to `u8 *`.
//!
//! Hypothesis (observed on `ido-7.1 -O2 -mips2` without compiler source):
//! 1. Assigning a float expression to a user `f32` local (`sv = expr; ... = (s16) sv;`) allocates
//!    the local to `$fv1` (`$f2`) rather than a round-robin temporary `$ft0..$ft5`, shifting the
//!    cyclic `$ftN` allocator by one slot for the rest of the function. Meanwhile IDO's scheduler
//!    already hoists trailing non-aliasing constant stores (`0x8E = 1`, `0x90 = 0.5f`) ahead of
//!    `trunc.w.s` stores (`0x7C`/`0x7E`) when the source writes the stores in ascending struct
//!    offset order.
//! 2. After a call clobbers `$v1` (which held signed constant `1` earlier), IDO reloads `1` into
//!    `$v1` for `*(s8 *)(p + off) = 1`, whereas `*(u8 *)(p + off) = 1` allocates the next
//!    round-robin temporary (`$t2`).
//!
//! On `aero-fighters-assaul` `func_802E988C` (`ido-7.1 -O2 -mips2`), the combined child takes the
//! saved best from score 270 directly to 0 (byte-identical).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};
use std::collections::{HashMap, HashSet};

const FAMILY: &str = "ido_branch_float_temp_inline";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 118,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn line_span_with_newline(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let mut s = start;
    while s > 0 && source[s - 1] != '\n' {
        s -= 1;
    }
    let mut e = end;
    while e < source.len() && source[e] != '\n' {
        e += 1;
    }
    if e < source.len() && source[e] == '\n' {
        e += 1;
    }
    (s, e)
}

fn parse_offset(text: &str) -> Option<i64> {
    let t = text.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else if let Some(hex) = t.strip_prefix("-0x").or_else(|| t.strip_prefix("-0X")) {
        i64::from_str_radix(hex, 16).ok().map(|v| -v)
    } else {
        t.parse::<i64>().ok()
    }
}

fn is_pure_float_expr(expr: &str) -> bool {
    let t = expr.trim();
    if t.is_empty() {
        return false;
    }
    // Must not be a bare numeric literal (keep e.g. `one = 1.0f;`).
    let bare_lit = re(r"^-?[0-9]+(?:\.[0-9]+)?[fF]?$");
    let chars = cs(t);
    if bare_lit.search(&chars, 0).is_some() {
        return false;
    }
    // Must not contain assignments, increment/decrement, or function calls.
    if t.contains('=') || t.contains("++") || t.contains("--") || t.contains(';') {
        return false;
    }
    let call_pat = re(r"\b[A-Za-z_][A-Za-z0-9_]*\s*\(");
    if call_pat.search(&chars, 0).is_some() {
        return false;
    }
    true
}

/// Find leaf `{ ... }` blocks inside `body_start..body_end` (blocks containing no nested `{`).
fn find_leaf_blocks(clean: &[char], body_start: usize, body_end: usize) -> Vec<(usize, usize)> {
    let mut stack = Vec::new();
    let mut leaves = Vec::new();
    let mut has_child = Vec::new();
    for i in body_start..body_end {
        match clean[i] {
            '{' => {
                if let Some(last) = has_child.last_mut() {
                    *last = true;
                }
                stack.push(i);
                has_child.push(false);
            }
            '}' => {
                if let (Some(open), Some(child)) = (stack.pop(), has_child.pop()) {
                    if !child {
                        leaves.push((open, i));
                    }
                }
            }
            _ => {}
        }
    }
    leaves
}

/// Parse a pointer-offset store statement on a single line:
/// `*(T *)(base + off) = rhs;` or `M2C_FIELD(base, T *, off) = rhs;`
fn parse_offset_store(line: &str) -> Option<(String, i64, String)> {
    let chars = cs(line);
    let deref_pat = re(&format!(
        r"^[ \t]*\*\([ \t]*[A-Za-z_][A-Za-z0-9_ \t]*\*[ \t]*\)\([ \t]*({IDENT})[ \t]*\+[ \t]*((?:0[xX][0-9a-fA-F]+)|[0-9]+)[ \t]*\)[ \t]*=[ \t]*(.+);[ \t]*$"
    ));
    if let Some(m) = deref_pat.search(&chars, 0) {
        let base: String = group(&chars, &m, 1).iter().collect();
        let off_s: String = group(&chars, &m, 2).iter().collect();
        let rhs: String = group(&chars, &m, 3).iter().collect();
        let off = parse_offset(&off_s)?;
        return Some((base, off, rhs));
    }
    let m2c_pat = re(&format!(
        r"^[ \t]*M2C_FIELD\([ \t]*({IDENT})[ \t]*,[ \t]*[A-Za-z_][A-Za-z0-9_ \t]*\*[ \t]*,[ \t]*((?:0[xX][0-9a-fA-F]+)|[0-9]+)[ \t]*\)[ \t]*=[ \t]*(.+);[ \t]*$"
    ));
    if let Some(m) = m2c_pat.search(&chars, 0) {
        let base: String = group(&chars, &m, 1).iter().collect();
        let off_s: String = group(&chars, &m, 2).iter().collect();
        let rhs: String = group(&chars, &m, 3).iter().collect();
        let off = parse_offset(&off_s)?;
        return Some((base, off, rhs));
    }
    None
}

fn contains_ident(text: &str, ident: &str) -> bool {
    let pat = re(&format!(r"\b{}\b", ident));
    let chars = cs(text);
    pat.search(&chars, 0).is_some()
}

fn replace_ident_with_paren(line: &str, ident: &str, expr: &str) -> String {
    let pat = re(&format!(r"\b{}\b", ident));
    let chars = cs(line);
    let matches = finditer(&pat, &chars, 0, chars.len());
    if matches.is_empty() {
        return line.to_string();
    }
    let trimmed = expr.trim();
    let wrapped = if trimmed.starts_with('(') && trimmed.ends_with(')') {
        trimmed.to_string()
    } else {
        format!("({})", trimmed)
    };
    let repl = cs(&wrapped);
    let edits: Vec<(usize, usize, Vec<char>)> = matches
        .into_iter()
        .map(|m| {
            let (s, e) = span(&m, 0);
            (s, e, repl.clone())
        })
        .collect();
    edit(&chars, &edits).into_iter().collect()
}

/// Whether `line` only computes another local, one `value`'s assignment does not read.
fn sets_another_value(line: &str, value: &str) -> bool {
    let chars = cs(line);
    let Some(m) = re(&format!(r"^[ \t]*({IDENT})[ \t]*=(?!=)[ \t]*(.+);[ \t]*$")).search(&chars, 0) else { return false };
    let lhs: String = group(&chars, &m, 1).iter().collect();
    let rhs: String = group(&chars, &m, 2).iter().collect();
    is_pure_float_expr(&rhs) && !contains_ident(value, &lhs)
}

/// Whether every mention of `var` after its declaration is, in a block without blocks inside, its assignment or a
/// store that follows it there with only stores between: another reader would lose the value.
fn stays_in_its_blocks(body: &[char], var: &str) -> bool {
    let whole = cs(&format!("{{{}}}", body.iter().collect::<String>()));
    let mentions = |text: &str| finditer(&re(&format!(r"\b{var}\b")), &cs(text), 0, text.chars().count()).len();
    let assigned = re(&format!(r"^[ \t]*{var}[ \t]*=(?!=)"));
    let mut inside = 0;
    for (open, close) in find_leaf_blocks(&whole, 1, whole.len() - 1) {
        let text: String = whole[open + 1..close].iter().collect();
        let mut live = false;
        let mut value = String::new();
        for line in text.split('\n') {
            let count = mentions(line);
            if assigned.search(&cs(line), 0).is_some() {
                live = true;
                value = line.to_string();
            } else if count > 0 && (!live || parse_offset_store(line).is_none()) {
                return false;
            } else if !line.trim().is_empty() && parse_offset_store(line).is_none() && !sets_another_value(line, &value) {
                live = false;
            }
            inside += count;
        }
    }
    // the declaration is the one mention outside
    let all: String = body.iter().collect();
    mentions(&all) == inside + 1
}

/// Normalize leaf blocks: inline branch-local `f32`/`float` temporaries into offset stores and
/// sort contiguous runs of independent same-base offset stores by ascending offset.
fn normalize_branch_float_temps_and_stores(
    source: &[char],
    clean: &[char],
    name: &[char],
    body_start: usize,
    body_end: usize,
) -> Option<Vec<char>> {
    let body = &clean[body_start..body_end];
    let decl_pat = re(&format!(
        r"(?m)^[ \t]*(?:register[ \t]+)?(?:f32|float)[ \t]+({IDENT})[ \t]*;"
    ));
    let mut float_decls: HashMap<String, (usize, usize)> = HashMap::new();
    for m in finditer(&decl_pat, body, 0, body.len()) {
        let var: String = group(body, &m, 1).iter().collect();
        let (ds, de) = span(&m, 0);
        let addr_pat = re(&format!(r"(?&)\s*{}\b", var));
        if addr_pat.search(body, 0).is_some() {
            continue;
        }
        if !stays_in_its_blocks(body, &var) {
            continue;
        }
        float_decls.insert(
            var,
            line_span_with_newline(source, body_start + ds, body_start + de),
        );
    }

    let leaves = find_leaf_blocks(clean, body_start, body_end);
    if leaves.is_empty() {
        return None;
    }

    let assign_pat = re(&format!(r"^[ \t]*({IDENT})[ \t]*=[ \t]*(.+);[ \t]*$"));
    let mut block_edits: Vec<(usize, usize, Vec<char>)> = Vec::new();
    let mut inlined_vars: HashSet<String> = HashSet::new();

    for (open, close) in leaves {
        let inner: String = source[open + 1..close].iter().collect();
        let raw_lines: Vec<&str> = inner.split('\n').collect();
        if raw_lines.len() < 2 {
            continue;
        }

        // Step 1: Inline branch-local float temp assignments into subsequent stores in this block.
        let mut temp_exprs: HashMap<String, String> = HashMap::new();
        let mut out_lines: Vec<String> = Vec::with_capacity(raw_lines.len());
        let mut block_changed = false;

        for &line in &raw_lines {
            let line_chars = cs(line);
            if let Some(m) = assign_pat.search(&line_chars, 0) {
                let lhs: String = group(&line_chars, &m, 1).iter().collect();
                let rhs: String = group(&line_chars, &m, 2).iter().collect();
                if float_decls.contains_key(&lhs) && is_pure_float_expr(&rhs) {
                    // Resolve any already-tracked temp used inside rhs.
                    let mut resolved = rhs.trim().to_string();
                    for (tv, te) in &temp_exprs {
                        if contains_ident(&resolved, tv) {
                            resolved = replace_ident_with_paren(&resolved, tv, te);
                        }
                    }
                    temp_exprs.insert(lhs.clone(), resolved);
                    inlined_vars.insert(lhs);
                    block_changed = true;
                    continue;
                }
            }

            let mut updated = line.to_string();
            if !temp_exprs.is_empty() {
                if let Some((_, _, _)) = parse_offset_store(line) {
                    for (tv, te) in &temp_exprs {
                        if contains_ident(&updated, tv) {
                            updated = replace_ident_with_paren(&updated, tv, te);
                            block_changed = true;
                        }
                    }
                } else {
                    // If a tracked temp is used in a non-store statement, abort inlining for this block.
                    let used_outside_store = temp_exprs
                        .keys()
                        .any(|tv| contains_ident(line, tv));
                    if used_outside_store {
                        out_lines.clear();
                        block_changed = false;
                        break;
                    }
                }
            }
            out_lines.push(updated);
        }

        if out_lines.is_empty() {
            continue;
        }

        // Step 2: Sort contiguous runs of independent same-base offset stores by ascending offset.
        let mut i = 0;
        while i < out_lines.len() {
            let Some((base, off, rhs)) = parse_offset_store(&out_lines[i]) else {
                i += 1;
                continue;
            };
            if contains_ident(&rhs, &base) {
                i += 1;
                continue;
            }
            let mut j = i + 1;
            let mut offsets = HashSet::new();
            offsets.insert(off);
            let mut items = vec![(off, i)];
            while j < out_lines.len() {
                let Some((b2, o2, r2)) = parse_offset_store(&out_lines[j]) else {
                    break;
                };
                if b2 != base || contains_ident(&r2, &base) || !offsets.insert(o2) {
                    break;
                }
                items.push((o2, j));
                j += 1;
            }
            if items.len() >= 2 {
                let already_sorted = items.windows(2).all(|w| w[0].0 < w[1].0);
                if !already_sorted {
                    let mut sorted = items.clone();
                    sorted.sort_by_key(|&(o, _)| o);
                    let reordered: Vec<String> =
                        sorted.iter().map(|&(_, idx)| out_lines[idx].clone()).collect();
                    for (k, s_line) in reordered.into_iter().enumerate() {
                        out_lines[i + k] = s_line;
                    }
                    block_changed = true;
                }
            }
            i = j;
        }

        if block_changed {
            let joined = out_lines.join("\n");
            block_edits.push((open + 1, close, cs(&joined)));
        }
    }

    if block_edits.is_empty() {
        return None;
    }

    block_edits.sort_by_key(|(s, e, _)| (*s, *e));
    let after_blocks = edit(source, &block_edits);

    // Step 3: Remove now-unused `f32`/`float` declarations of inlined temporaries.
    if let Some(part2) = view(&after_blocks, name) {
        let b2_start = part2.opening + 1;
        let b2_end = part2.end - 1;
        let b2 = &part2.clean[b2_start..b2_end];
        let mut decl_removals = Vec::new();
        for var in &inlined_vars {
            let use_pat = re(&format!(r"\b{}\b", var));
            let matches = finditer(&use_pat, b2, 0, b2.len());
            if matches.len() == 1 {
                let (ms, me) = span(&matches[0], 0);
                decl_removals.push(line_span_with_newline(
                    &after_blocks,
                    b2_start + ms,
                    b2_start + me,
                ));
            }
        }
        if !decl_removals.is_empty() {
            decl_removals.sort_by_key(|&(s, e)| (s, e));
            let edits: Vec<(usize, usize, Vec<char>)> = decl_removals
                .into_iter()
                .map(|(s, e)| (s, e, Vec::new()))
                .collect();
            return Some(edit(&after_blocks, &edits));
        }
    }
    Some(after_blocks)
}

/// Flip small non-negative constant `s8 *` offset stores to `u8 *`:
/// `*(s8 *)(base + off) = K;` -> `*(u8 *)(base + off) = K;`
/// `M2C_FIELD(base, s8 *, off) = K;` -> `M2C_FIELD(base, u8 *, off) = K;`
fn flip_signed_byte_const_stores(
    source: &[char],
    clean: &[char],
    body_start: usize,
    body_end: usize,
) -> Vec<Vec<char>> {
    let body = &clean[body_start..body_end];
    let pat1 = re(
        r"\*\([ \t]*(s8)[ \t]*\*[ \t]*\)\([^;]+\)[ \t]*=[ \t]*([0-9]+|0[xX][0-9a-fA-F]+)[ \t]*;",
    );
    let pat2 = re(
        r"M2C_FIELD\([^,]+,[ \t]*(s8)[ \t]*\*[ \t]*,[^)]+\)[ \t]*=[ \t]*([0-9]+|0[xX][0-9a-fA-F]+)[ \t]*;",
    );
    let mut hits: Vec<(usize, usize)> = Vec::new();
    for pat in [&pat1, &pat2] {
        for m in finditer(pat, body, 0, body.len()) {
            let val_s: String = group(body, &m, 2).iter().collect();
            let Some(v) = parse_offset(&val_s) else {
                continue;
            };
            if !(0..=127).contains(&v) {
                continue;
            }
            let (s, e) = span(&m, 1);
            hits.push((body_start + s, body_start + e));
        }
    }
    hits.sort_by_key(|&(s, e)| (s, e));
    hits.dedup();
    if hits.is_empty() {
        return vec![];
    }

    let mut out = Vec::new();
    if hits.len() >= 2 {
        let edits: Vec<(usize, usize, Vec<char>)> =
            hits.iter().map(|&(s, e)| (s, e, cs("u8"))).collect();
        out.push(edit(source, &edits));
    }
    for (s, e) in hits {
        if out.len() == 4 {
            break;
        }
        out.push(edit(source, &[(s, e, cs("u8"))]));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body_start = part.opening + 1;
    let body_end = part.end - 1;

    let normalized = normalize_branch_float_temps_and_stores(
        source,
        &part.clean,
        name,
        body_start,
        body_end,
    );

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut push_unique = |cand: Vec<char>| {
        if cand != source && !out.iter().any(|(_, existing)| existing == &cand) && out.len() < LIMIT
        {
            out.push((cs(FAMILY), cand));
        }
    };

    if let Some(ref norm) = normalized {
        // Combined child first: normalized arms + unsigned constant byte store(s).
        if let Some(norm_part) = view(norm, name) {
            for combined in flip_signed_byte_const_stores(
                norm,
                &norm_part.clean,
                norm_part.opening + 1,
                norm_part.end - 1,
            ) {
                push_unique(combined);
            }
        }
        // Normalized arms alone.
        push_unique(norm.clone());
    }

    // Unsigned constant byte store(s) alone.
    for flipped in flip_signed_byte_const_stores(source, &part.clean, body_start, body_end) {
        push_unique(flipped);
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_branch_float_temp_inline.variants" => {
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
    fn inlines_branch_float_temps_sorts_offsets_and_flips_byte_store() {
        let before = "\
void copy_matrix(void *, void *);
extern f32 D_80344090;
extern f32 D_80344094;
extern f32 D_80344098;
extern f32 D_8034409C;
extern f32 D_803440A0;

void func_802E988C(u8 *arg0, s32 arg1, s32 arg2, s32 arg3) {
    f32 one;
    f32 temp;
    f32 sv;
    void *temp_v0;

    one = 1.0f;
    *(s32 *)arg0 = arg1;
    if (arg3 == 1) {
        *(s16 *)(arg0 + 0x7A) = (s16) (one * 255.0f);
        *(s16 *)(arg0 + 0x7C) = (s16) (D_80344090 * 255.0f);
        sv = D_80344094 * 255.0f;
        *(s16 *)(arg0 + 0x8E) = 1;
        *(f32 *)(arg0 + 0x90) = 0.5f;
        *(s16 *)(arg0 + 0x7E) = (s16) sv;
    } else if (arg3 == 2) {
        *(s16 *)(arg0 + 0x7A) = (s16) (D_80344098 * 255.0f);
        sv = D_8034409C * 255.0f;
        temp = one * 255.0f;
        *(s16 *)(arg0 + 0x8E) = 1;
        *(s16 *)(arg0 + 0x7C) = (s16) sv;
        *(s16 *)(arg0 + 0x7E) = (s16) temp;
        *(f32 *)(arg0 + 0x90) = 0.5f;
    } else if (arg3 == 5) {
        temp = one * 255.0f;
        *(s16 *)(arg0 + 0x7A) = (s16) temp;
        *(s16 *)(arg0 + 0x8E) = 1;
        *(s16 *)(arg0 + 0x7E) = (s16) temp;
        *(s16 *)(arg0 + 0x7C) = (s16) (D_803440A0 * 255.0f);
        *(f32 *)(arg0 + 0x90) = 0.5f;
    }
    temp_v0 = *(void **)(arg0 + 0xB4);
    ((void (*)(void *, f32))(*(s32 *)((s8 *)temp_v0 + 0x1C)))((s8 *)arg0 + *(s16 *)((s8 *)temp_v0 + 0x18) + 4, 0.0f);
    copy_matrix(arg0 + 8, (void *)arg2);
    *(s8 *)(arg0 + 0xB0) = 1;
}
";
        let expected = "\
void copy_matrix(void *, void *);
extern f32 D_80344090;
extern f32 D_80344094;
extern f32 D_80344098;
extern f32 D_8034409C;
extern f32 D_803440A0;

void func_802E988C(u8 *arg0, s32 arg1, s32 arg2, s32 arg3) {
    f32 one;
    void *temp_v0;

    one = 1.0f;
    *(s32 *)arg0 = arg1;
    if (arg3 == 1) {
        *(s16 *)(arg0 + 0x7A) = (s16) (one * 255.0f);
        *(s16 *)(arg0 + 0x7C) = (s16) (D_80344090 * 255.0f);
        *(s16 *)(arg0 + 0x7E) = (s16) (D_80344094 * 255.0f);
        *(s16 *)(arg0 + 0x8E) = 1;
        *(f32 *)(arg0 + 0x90) = 0.5f;
    } else if (arg3 == 2) {
        *(s16 *)(arg0 + 0x7A) = (s16) (D_80344098 * 255.0f);
        *(s16 *)(arg0 + 0x7C) = (s16) (D_8034409C * 255.0f);
        *(s16 *)(arg0 + 0x7E) = (s16) (one * 255.0f);
        *(s16 *)(arg0 + 0x8E) = 1;
        *(f32 *)(arg0 + 0x90) = 0.5f;
    } else if (arg3 == 5) {
        *(s16 *)(arg0 + 0x7A) = (s16) (one * 255.0f);
        *(s16 *)(arg0 + 0x7C) = (s16) (D_803440A0 * 255.0f);
        *(s16 *)(arg0 + 0x7E) = (s16) (one * 255.0f);
        *(s16 *)(arg0 + 0x8E) = 1;
        *(f32 *)(arg0 + 0x90) = 0.5f;
    }
    temp_v0 = *(void **)(arg0 + 0xB4);
    ((void (*)(void *, f32))(*(s32 *)((s8 *)temp_v0 + 0x1C)))((s8 *)arg0 + *(s16 *)((s8 *)temp_v0 + 0x18) + 4, 0.0f);
    copy_matrix(arg0 + 8, (void *)arg2);
    *(u8 *)(arg0 + 0xB0) = 1;
}
";
        let out = variants(&cs(before), &cs("func_802E988C"));
        assert!(!out.is_empty());
        assert_eq!(out[0], (cs(FAMILY), cs(expected)));
    }

    #[test]
    fn skips_already_ordered_unsigned_function() {
        let clean = "\
void f(u8 *arg0, s32 arg1) {
    if (arg1 == 1) {
        *(s16 *)(arg0 + 0x10) = 1;
        *(s16 *)(arg0 + 0x14) = 2;
    }
    *(u8 *)(arg0 + 0x20) = 1;
}
";
        assert!(variants(&cs(clean), &cs("f")).is_empty());
    }

    #[test]
    fn a_temporary_read_after_its_arm_stays() {
        let body = |rest: &str| cs(&format!("\n    f32 v;\n    if (x) {{\n        v = a * b;\n        *(f32 *)(p + 4) = v;\n    }}\n{rest}"));
        assert!(stays_in_its_blocks(&body(""), "v"));
        assert!(!stays_in_its_blocks(&body("    y = v;\n"), "v"));
        assert!(!stays_in_its_blocks(&cs("\n    f32 v;\n    if (x) {\n        v = -a;\n    } else {\n        v = a;\n    }\n    y = v;\n"), "v"));
    }
}
