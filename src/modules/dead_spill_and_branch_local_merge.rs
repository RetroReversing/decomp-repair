//! Rust-only repair: simultaneously drop dead write-only scalar locals (such as m2c's
//! `sp24 = temp_fv1;` spill copies) and merge branch-join result locals (`if (...) { r0 = x0 / len; ... }
//! else { r0 = 0.0f; ... }`) back into their dead pre-branch source locals (`x0`, ...), offering both
//! original and first-use declaration order for IDO 7.1 top-down stack slot allocation.
//!
//! ```text
//! void f(..., void *out) {                        void f(..., void *out) {
//!   f32 var_fa1;                                    f32 temp_fv1;
//!   f32 sp24;                                       f32 temp_ft4;
//!   register f32 sp20;                              f32 temp_ft5;
//!   f32 sp1C;                                       f32 temp_fv0;
//!   register f32 temp_ft4;
//!   f32 temp_ft5;                                   temp_fv1 = ...;
//!   f32 temp_fv0;                                   temp_ft4 = ...;
//!   f32 temp_fv1;                                   temp_ft5 = ...;
//!   f32 sp2C;                                       temp_fv0 = sqrtf(...);
//!   f32 var_fa0;                             ->     if (temp_fv0 != 0.0f) {
//!   temp_fv1 = ...; sp24 = temp_fv1;                  temp_fv1 = temp_fv1 / temp_fv0;
//!   temp_ft4 = ...; sp20 = temp_ft4;                  temp_ft4 = temp_ft4 / temp_fv0;
//!   temp_ft5 = ...; sp1C = temp_ft5;                  temp_ft5 = temp_ft5 / temp_fv0;
//!   temp_fv0 = sqrtf(...);                          } else {
//!   if (temp_fv0 != 0.0f) {                           temp_fv1 = 0.0f;
//!     var_fa0 = temp_fv1 / temp_fv0;                  temp_ft4 = 0.0f;
//!     var_fa1 = temp_ft4 / temp_fv0;                  temp_ft5 = 1.0f;
//!     sp2C    = temp_ft5 / temp_fv0;                }
//!   } else { ... }                                  ...
//! }                                               }
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, a 62-instruction vector-normalization helper in an N64
//! flight-combat game, score 15 -> 0):
//! Hypothesis (unconfirmed in IDO source, which is proprietary): under IDO 7.1 `-O2`, every
//! top-level local reserves a frame slot in declaration order. Dropping the 3 dead m2c spill
//! copies alone regresses 15 -> 24 (frame `0x50` -> `0x40`, still larger than target `0x38`),
//! and merging the 3 branch-result locals alone regresses 15 -> 21. Only applying both together
//! drops the frame to `0x38` (15 -> 3), and ordering the surviving 4 declarations in first-use
//! order closes the remaining stack-slot swap (3 -> 0). Existing single-pair `float_local_merge`
//! skips `register`-qualified declarations, leaves dead write-only copies intact, and cannot
//! apply all component merges plus declaration ordering in one step.

use std::collections::{HashMap, HashSet};

use super::csource::find;
use super::declaration_front::declaration_block;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "dead_spill_and_branch_local_merge";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &["any"],
    directives: false,
    sdk: false,
};

#[derive(Clone, Debug)]
struct ScalarDecl {
    indent: String,
    base_type: String,
    name: String,
    has_register: bool,
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn parse_scalar_decl(line: &str) -> Option<ScalarDecl> {
    let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
    let indent = line[..indent_len].to_string();
    let trimmed = line.trim();
    let body = trimmed.strip_suffix(';')?;
    if body.contains('=')
        || body.contains(',')
        || body.contains('[')
        || body.contains('(')
        || body.contains('{')
        || body.contains('}')
        || body.contains('*')
        || body.starts_with("static ")
        || body.starts_with("extern ")
        || body.starts_with("typedef ")
    {
        return None;
    }
    let words: Vec<&str> = body.split_whitespace().collect();
    if words.len() < 2 {
        return None;
    }
    let name = *words.last()?;
    if name.is_empty()
        || !is_ident_start(name.as_bytes()[0])
        || !name.bytes().all(is_ident_char)
    {
        return None;
    }
    let mut has_register = false;
    let mut base_words = Vec::new();
    for &w in &words[..words.len() - 1] {
        match w {
            "register" => has_register = true,
            "const" | "volatile" => return None,
            _ => base_words.push(w),
        }
    }
    if base_words.is_empty() {
        return None;
    }
    let base_type = base_words.join(" ");
    match base_type.as_str() {
        "f32" | "f64" | "float" | "double" | "s8" | "u8" | "s16" | "u16" | "s32" | "u32"
        | "s64" | "u64" | "char" | "short" | "int" | "long" | "unsigned char"
        | "unsigned short" | "unsigned int" | "unsigned long" | "signed char"
        | "signed short" | "signed int" | "signed long" => {}
        _ => return None,
    }
    Some(ScalarDecl {
        indent,
        base_type,
        name: name.to_string(),
        has_register,
    })
}

/// Find all standalone identifier occurrences of `ident` in `text` (skipping member accesses `.ident` / `->ident`).
fn ident_positions(text: &str, ident: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let ib = ident.as_bytes();
    let mut out = Vec::new();
    if ib.is_empty() || bytes.len() < ib.len() {
        return out;
    }
    let mut i = 0;
    while i + ib.len() <= bytes.len() {
        if &bytes[i..i + ib.len()] == ib {
            let before_ok = i == 0 || !is_ident_char(bytes[i - 1]);
            let after_ok = i + ib.len() == bytes.len() || !is_ident_char(bytes[i + ib.len()]);
            if before_ok && after_ok {
                // Skip member accesses like `.foo` or `->foo`.
                let mut j = i;
                while j > 0 && bytes[j - 1].is_ascii_whitespace() {
                    j -= 1;
                }
                let is_member = (j >= 1 && bytes[j - 1] == b'.')
                    || (j >= 2 && bytes[j - 2] == b'-' && bytes[j - 1] == b'>');
                if !is_member {
                    out.push(i);
                }
                i += ib.len();
                continue;
            }
        }
        i += 1;
    }
    out
}

fn is_address_taken(text: &str, ident: &str) -> bool {
    let bytes = text.as_bytes();
    for pos in ident_positions(text, ident) {
        let mut j = pos;
        while j > 0 && bytes[j - 1].is_ascii_whitespace() {
            j -= 1;
        }
        if j >= 1 && bytes[j - 1] == b'&' && !(j >= 2 && bytes[j - 2] == b'&') {
            return true;
        }
    }
    false
}

/// Parse a simple assignment line `lhs = rhs;` (not `==`, `!=`, `<=`, `>=`, `+=`, etc.).
fn parse_simple_assign(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim();
    let stmt = trimmed.strip_suffix(';')?;
    let bytes = stmt.as_bytes();
    let mut i = 0;
    while i < bytes.len() && is_ident_char(bytes[i]) {
        i += 1;
    }
    if i == 0 || !is_ident_start(bytes[0]) {
        return None;
    }
    let lhs = &stmt[..i];
    let rest = stmt[i..].trim_start();
    let rhs = rest.strip_prefix('=')?;
    if rhs.starts_with('=') {
        return None;
    }
    let rhs = rhs.trim();
    if rhs.is_empty() {
        return None;
    }
    Some((lhs, rhs))
}

fn is_pure_rhs(rhs: &str) -> bool {
    if rhs.contains('(')
        || rhs.contains("++")
        || rhs.contains("--")
        || rhs.contains(';')
        || rhs.contains('{')
        || rhs.contains('}')
    {
        return false;
    }
    // Reject embedded assignment `=` (allow `==`, `!=`, `<=`, `>=`).
    let b = rhs.as_bytes();
    for i in 0..b.len() {
        if b[i] == b'=' {
            let prev = if i > 0 { b[i - 1] } else { 0 };
            let next = if i + 1 < b.len() { b[i + 1] } else { 0 };
            if next == b'=' || matches!(prev, b'=' | b'!' | b'<' | b'>') {
                continue;
            }
            return false;
        }
    }
    true
}

/// Replace all standalone identifier occurrences according to `renames` (skipping `.name` / `->name`).
fn rename_idents(text: &str, renames: &HashMap<String, String>) -> String {
    if renames.is_empty() {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if is_ident_start(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_ident_char(bytes[i]) {
                i += 1;
            }
            let word = &text[start..i];
            if let Some(repl) = renames.get(word) {
                let mut j = start;
                while j > 0 && bytes[j - 1].is_ascii_whitespace() {
                    j -= 1;
                }
                let is_member = (j >= 1 && bytes[j - 1] == b'.')
                    || (j >= 2 && bytes[j - 2] == b'-' && bytes[j - 1] == b'>');
                if !is_member {
                    out.push_str(repl);
                    continue;
                }
            }
            out.push_str(word);
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

#[derive(Debug)]
struct IfElseBlock {
    if_line: usize,
    else_line: usize,
    end_line: usize,
}

/// Find simple flat `if (...) { ... } else { ... }` blocks in `body_lines` (no nested braces inside arms).
fn find_flat_if_else_blocks(body_lines: &[String]) -> Vec<IfElseBlock> {
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < body_lines.len() {
        let t = body_lines[i].trim();
        if t.starts_with("if ") && t.ends_with('{') {
            let mut j = i + 1;
            let mut valid = true;
            let mut else_line = None;
            while j < body_lines.len() {
                let tj = body_lines[j].trim();
                if tj == "} else {" {
                    else_line = Some(j);
                    break;
                }
                if tj.contains('{') || tj.contains('}') {
                    valid = false;
                    break;
                }
                j += 1;
            }
            if valid {
                if let Some(el) = else_line {
                    let mut k = el + 1;
                    let mut end_line = None;
                    while k < body_lines.len() {
                        let tk = body_lines[k].trim();
                        if tk == "}" {
                            end_line = Some(k);
                            break;
                        }
                        if tk.contains('{') || tk.contains('}') {
                            valid = false;
                            break;
                        }
                        k += 1;
                    }
                    if valid {
                        if let Some(end) = end_line {
                            blocks.push(IfElseBlock {
                                if_line: i,
                                else_line: el,
                                end_line: end,
                            });
                            i = end + 1;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    blocks
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else {
        return vec![];
    };
    let body: String = source[start..end].iter().collect();
    let Some((lines, decl_start, decl_end)) = declaration_block(&body) else {
        return vec![];
    };
    if decl_end <= decl_start + 1 {
        return vec![];
    }

    let mut scalar_decls: Vec<ScalarDecl> = Vec::new();
    let mut scalar_by_name: HashMap<String, usize> = HashMap::new();
    for line in &lines[decl_start..decl_end] {
        if let Some(sd) = parse_scalar_decl(line) {
            if !scalar_by_name.contains_key(&sd.name) {
                scalar_by_name.insert(sd.name.clone(), scalar_decls.len());
                scalar_decls.push(sd);
            }
        }
    }
    if scalar_decls.len() < 2 {
        return vec![];
    }

    let rest_lines: Vec<String> = lines[decl_end..].to_vec();
    let rest_joined = rest_lines.concat();

    let mut addr_taken: HashSet<String> = HashSet::new();
    for sd in &scalar_decls {
        if is_address_taken(&rest_joined, &sd.name) {
            addr_taken.insert(sd.name.clone());
        }
    }

    // Step 1: identify dead write-only scalar locals (e.g. m2c's `sp24 = temp_fv1;`).
    let mut dead_locals: HashSet<String> = HashSet::new();
    let mut dead_line_indices: HashSet<usize> = HashSet::new();
    for sd in &scalar_decls {
        if addr_taken.contains(&sd.name) {
            continue;
        }
        let mut total_occ = 0usize;
        let mut assign_lines = Vec::new();
        let mut all_pure_assigns = true;
        for (li, line) in rest_lines.iter().enumerate() {
            let occs = ident_positions(line, &sd.name);
            if occs.is_empty() {
                continue;
            }
            total_occ += occs.len();
            if occs.len() == 1 {
                if let Some((lhs, rhs)) = parse_simple_assign(line) {
                    if lhs == sd.name && is_pure_rhs(rhs) && ident_positions(rhs, &sd.name).is_empty() {
                        assign_lines.push(li);
                        continue;
                    }
                }
            }
            all_pure_assigns = false;
            break;
        }
        if total_occ > 0 && all_pure_assigns && !assign_lines.is_empty() {
            dead_locals.insert(sd.name.clone());
            for li in assign_lines {
                dead_line_indices.insert(li);
            }
        }
    }

    // Build body lines with dead write-only assignments stripped.
    let stripped_rest: Vec<String> = rest_lines
        .iter()
        .enumerate()
        .filter(|(li, _)| !dead_line_indices.contains(li))
        .map(|(_, l)| l.clone())
        .collect();

    // Step 2: find simultaneous branch-result -> pre-branch-source local merges in flat if/else blocks.
    let if_blocks = find_flat_if_else_blocks(&stripped_rest);
    let mut renames: HashMap<String, String> = HashMap::new();

    for blk in &if_blocks {
        let before_text = stripped_rest[..blk.if_line].concat();
        let after_text = if blk.end_line + 1 < stripped_rest.len() {
            stripped_rest[blk.end_line + 1..].concat()
        } else {
            String::new()
        };
        let cond_line = &stripped_rest[blk.if_line];
        let then_lines = &stripped_rest[blk.if_line + 1..blk.else_line];
        let else_lines = &stripped_rest[blk.else_line + 1..blk.end_line];

        let mut then_assigns: HashMap<String, Vec<(usize, String)>> = HashMap::new();
        for (idx, line) in then_lines.iter().enumerate() {
            if let Some((lhs, rhs)) = parse_simple_assign(line) {
                then_assigns
                    .entry(lhs.to_string())
                    .or_default()
                    .push((idx, rhs.to_string()));
            }
        }
        let mut else_assigns: HashMap<String, Vec<(usize, String)>> = HashMap::new();
        for (idx, line) in else_lines.iter().enumerate() {
            if let Some((lhs, rhs)) = parse_simple_assign(line) {
                else_assigns
                    .entry(lhs.to_string())
                    .or_default()
                    .push((idx, rhs.to_string()));
            }
        }

        let mut block_pairs: Vec<(String, String)> = Vec::new();
        let mut used_srcs: HashSet<String> = HashSet::new();

        for dst_sd in &scalar_decls {
            let dst = &dst_sd.name;
            if dead_locals.contains(dst)
                || addr_taken.contains(dst)
                || renames.contains_key(dst)
                || !then_assigns.contains_key(dst)
                || !else_assigns.contains_key(dst)
            {
                continue;
            }
            // `dst` must not be mentioned before the `if`.
            if !ident_positions(&before_text, dst).is_empty()
                || !ident_positions(cond_line, dst).is_empty()
            {
                continue;
            }

            // Look for a unique pre-branch local `src` of the same base type read ONLY in `dst`'s
            // own assignment(s) inside this if/else, and dead after the if/else.
            let mut candidate_srcs: Vec<String> = Vec::new();
            for src_sd in &scalar_decls {
                let src = &src_sd.name;
                if src == dst
                    || src_sd.base_type != dst_sd.base_type
                    || dead_locals.contains(src)
                    || addr_taken.contains(src)
                    || used_srcs.contains(src)
                    || renames.contains_key(src)
                {
                    continue;
                }
                // `src` must be mentioned before the `if` and dead after the `if/else` and not in condition.
                if ident_positions(&before_text, src).is_empty()
                    || !ident_positions(&after_text, src).is_empty()
                    || !ident_positions(cond_line, src).is_empty()
                {
                    continue;
                }
                // `src` must appear on the RHS of at least one `dst = ...` assignment in either arm,
                // and nowhere else in either arm.
                let mut read_in_dst = false;
                let mut read_elsewhere = false;
                for line in then_lines.iter().chain(else_lines.iter()) {
                    if ident_positions(line, src).is_empty() {
                        continue;
                    }
                    if let Some((lhs, rhs)) = parse_simple_assign(line) {
                        if lhs == dst && !ident_positions(rhs, src).is_empty() {
                            read_in_dst = true;
                            continue;
                        }
                    }
                    read_elsewhere = true;
                    break;
                }
                if read_in_dst && !read_elsewhere {
                    candidate_srcs.push(src.clone());
                }
            }
            if candidate_srcs.len() == 1 {
                let src = candidate_srcs.pop().unwrap();
                used_srcs.insert(src.clone());
                block_pairs.push((dst.clone(), src));
            }
        }

        for (dst, src) in block_pairs {
            renames.insert(dst, src);
        }
    }

    // Only trigger when we have either (dead spills + branch merges) or >= 2 simultaneous branch merges.
    if renames.is_empty() || (dead_locals.is_empty() && renames.len() < 2) {
        return vec![];
    }

    let dropped_decls: HashSet<String> = dead_locals
        .iter()
        .chain(renames.keys())
        .cloned()
        .collect();

    let transformed_rest: Vec<String> = stripped_rest
        .iter()
        .map(|l| rename_idents(l, &renames))
        .collect();
    let transformed_rest_joined = transformed_rest.concat();

    let prefix: String = source[..start].iter().collect();
    let suffix: String = source[end..].iter().collect();

    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut emit = |decl_lines: Vec<String>| {
        if out.len() >= LIMIT {
            return;
        }
        let mut rebuilt: Vec<String> =
            Vec::with_capacity(decl_start + decl_lines.len() + transformed_rest.len());
        rebuilt.extend_from_slice(&lines[..decl_start]);
        rebuilt.extend(decl_lines);
        rebuilt.extend(transformed_rest.iter().cloned());
        let new_body = rebuilt.concat();
        if new_body == body || !seen.insert(new_body.clone()) {
            return;
        }
        let full = format!("{prefix}{new_body}{suffix}");
        out.push((cs(FAMILY), cs(&full)));
    };

    // Collect surviving declaration lines in original order.
    let mut surviving_orig: Vec<(Option<ScalarDecl>, String)> = Vec::new();
    for line in &lines[decl_start..decl_end] {
        if let Some(sd) = parse_scalar_decl(line) {
            if dropped_decls.contains(&sd.name) {
                continue;
            }
            surviving_orig.push((Some(sd), line.clone()));
        } else {
            surviving_orig.push((None, line.clone()));
        }
    }

    // Build first-use ordered scalar declarations (non-scalars stay in their relative positions).
    let build_first_use = |strip_register: bool| -> Vec<String> {
        let mut scalar_items: Vec<(usize, usize, String)> = Vec::new();
        for (pos, (sd_opt, line)) in surviving_orig.iter().enumerate() {
            if let Some(sd) = sd_opt {
                let first_occ = ident_positions(&transformed_rest_joined, &sd.name)
                    .into_iter()
                    .next()
                    .unwrap_or(usize::MAX);
                let line_ending = if line.ends_with("\r\n") {
                    "\r\n"
                } else if line.ends_with('\n') {
                    "\n"
                } else {
                    ""
                };
                let decl_line = if strip_register && sd.has_register {
                    format!("{}{} {};{}", sd.indent, sd.base_type, sd.name, line_ending)
                } else {
                    line.clone()
                };
                scalar_items.push((first_occ, pos, decl_line));
            }
        }
        scalar_items.sort_by_key(|(occ, pos, _)| (*occ, *pos));
        let mut sit = scalar_items.into_iter();
        let mut result = Vec::with_capacity(surviving_orig.len());
        for (sd_opt, line) in &surviving_orig {
            if sd_opt.is_some() {
                result.push(sit.next().unwrap().2);
            } else {
                result.push(line.clone());
            }
        }
        result
    };

    // Variant 1: first-use order, `register` stripped (IDO 7.1 top-down stack order).
    emit(build_first_use(true));
    // Variant 2: first-use order, `register` preserved.
    emit(build_first_use(false));
    // Variant 3: original declaration order, `register` stripped.
    let orig_no_reg: Vec<String> = surviving_orig
        .iter()
        .map(|(sd_opt, line)| match sd_opt {
            Some(sd) if sd.has_register => {
                let line_ending = if line.ends_with("\r\n") {
                    "\r\n"
                } else if line.ends_with('\n') {
                    "\n"
                } else {
                    ""
                };
                format!("{}{} {};{}", sd.indent, sd.base_type, sd.name, line_ending)
            }
            _ => line.clone(),
        })
        .collect();
    emit(orig_no_reg);
    // Variant 4: original declaration order, `register` preserved.
    let orig_keep: Vec<String> = surviving_orig.iter().map(|(_, l)| l.clone()).collect();
    emit(orig_keep);

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_spill_and_branch_local_merge.variants" => {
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
    fn drops_dead_spills_and_merges_branch_results_in_first_use_order() {
        let src = "\
f32 sqrt_helper(f32);

void normalize_vec(f32 a0, f32 a1, f32 a2, f32 a3, f32 a4, f32 a5, f32 t, f32 b0, f32 b1, f32 b2, void *out) {
    f32 var_fa1;
    f32 sp24;
    register f32 sp20;
    f32 sp1C;
    register f32 temp_ft4;
    f32 temp_ft5;
    f32 temp_fv0;
    f32 temp_fv1;
    f32 sp2C;
    f32 var_fa0;

    temp_fv1 = (((a3 - a0) * t) + a0) - b0;
    sp24 = temp_fv1;
    temp_ft4 = (((a4 - a1) * t) + a1) - b1;
    sp20 = temp_ft4;
    temp_ft5 = (((a5 - a2) * t) + a2) - b2;
    sp1C = temp_ft5;
    temp_fv0 = sqrt_helper((temp_fv1 * temp_fv1) + (temp_ft4 * temp_ft4) + (temp_ft5 * temp_ft5));
    if (temp_fv0 != 0.0f) {
        var_fa0 = temp_fv1 / temp_fv0;
        var_fa1 = temp_ft4 / temp_fv0;
        sp2C = temp_ft5 / temp_fv0;
    } else {
        var_fa0 = 0.0f;
        var_fa1 = 0.0f;
        sp2C = 1.0f;
    }
    (*(f32 *)((char *)(out) + 0)) = var_fa0;
    (*(f32 *)((char *)(out) + 4)) = var_fa1;
    (*(f32 *)((char *)(out) + 8)) = sp2C;
}
";
        let res = variants(&cs(src), &cs("normalize_vec"));
        assert!(!res.is_empty());
        assert!(res.iter().all(|(f, _)| f.iter().collect::<String>() == FAMILY));
        let first: String = res[0].1.iter().collect();
        let expected_decls = "\
    f32 temp_fv1;
    f32 temp_ft4;
    f32 temp_ft5;
    f32 temp_fv0;
";
        assert!(
            first.contains(expected_decls),
            "expected surviving decls in first-use order:\n{first}"
        );
        assert!(!first.contains("sp24"));
        assert!(!first.contains("sp20"));
        assert!(!first.contains("sp1C"));
        assert!(!first.contains("var_fa0"));
        assert!(!first.contains("var_fa1"));
        assert!(!first.contains("sp2C"));
        assert!(first.contains("temp_fv1 = temp_fv1 / temp_fv0;"));
        assert!(first.contains("temp_ft4 = temp_ft4 / temp_fv0;"));
        assert!(first.contains("temp_ft5 = temp_ft5 / temp_fv0;"));
        assert!(first.contains("(*(f32 *)((char *)(out) + 8)) = temp_ft5;"));
    }

    #[test]
    fn skips_when_source_is_still_live_after_branch() {
        let src = "\
f32 sqrt_helper(f32);

f32 keep_source(f32 a, f32 b) {
    f32 dx;
    f32 dy;
    f32 len;
    f32 nx;
    f32 ny;

    dx = a - b;
    dy = a + b;
    len = sqrt_helper(dx * dx + dy * dy);
    if (len != 0.0f) {
        nx = dx / len;
        ny = dy / len;
    } else {
        nx = 0.0f;
        ny = 1.0f;
    }
    return nx + ny + dx + dy;
}
";
        assert!(variants(&cs(src), &cs("keep_source")).is_empty());
    }
}
