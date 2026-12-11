//! Rust-only repair: merge a split 4x4 float matrix on the stack (`char spX[0x30..0x3C]` + `f32 spY[3]` where
//! `Y == X + 0x30`) into `f32 spX[4][4]`, order `spXX` stack declarations (arrays and scalars) highest-offset
//! first for IDO, optionally stage a leading `if (call(...) <op> rhs)` return value into an `s32` local filling
//! a 4-byte gap immediately above the matrix (`next_higher_sp == X + 0x44`), and optionally pad remaining
//! 4-byte-aligned gaps between consecutive `spXX` declarations with `s32 __repair_pad_<hex>[N]`.
//!
//! ```text
//! f32 sp98[2];                         char spA0[0x8];
//! f32 sp90[2];                         f32 sp98[2];
//! char spA0[0x8];                 ->   f32 sp90[2];
//! f32 sp7C[3];                         s32 __repair_cond_ret;
//! char sp4C[0x30];                     f32 sp4C[4][4];
//! ...                                  ...
//! if (f(...) > 0) {                    __repair_cond_ret = f(...);
//!     sp3C[2] = sp7C[0];               if (__repair_cond_ret > 0) {
//!                                          sp3C[2] = sp4C[3][0];
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2`, `func_802C35B8` in Aero Fighters Assault, score 5 -> 0 from `plain.c`):
//! m2c splits a 64-byte (`0x40`) `Mtx` (`f32[4][4]`) whose fourth row's `x, y, z` elements are copied out and
//! restored around `math_mtx4Identity` into `char sp4C[0x30]` (rows 0..2) plus `f32 sp7C[3]` (row 3's first
//! three floats), losing the 4 bytes of `sp4C[3][3]` at `0x88`. IDO lays out stack locals highest-offset first
//! in declaration order, and reserves a 4-byte stack slot for each declared `s32` local even when its value
//! stays in a register. Merging the split matrix into `f32 sp4C[4][4]`, sorting `spXX` arrays descending by
//! hex offset, and capturing the leading `if (call(...) > 0)` return value in an `s32` local at `0x8C`
//! reproduces the exact `0xA8` stack frame and all slot offsets.
use super::aero_text::{match_close, text};
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_stack_matrix_merge",
    families: &["ido_stack_matrix_merge"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_stack_matrix_merge";
const COND_LOCAL: &str = "__repair_cond_ret";

fn parse_uint(s: &str) -> Option<usize> {
    let s = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        usize::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

fn sp_offset(ident: &str) -> Option<usize> {
    let hex = ident.strip_prefix("sp")?;
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    usize::from_str_radix(hex, 16).ok()
}

fn elem_size(ty: &str) -> Option<usize> {
    match ty.trim() {
        "char" | "s8" | "u8" | "signed char" | "unsigned char" => Some(1),
        "short" | "s16" | "u16" | "signed short" | "unsigned short" => Some(2),
        "int" | "unsigned" | "unsigned int" | "s32" | "u32" | "f32" | "float" | "long" => Some(4),
        "f64" | "double" | "s64" | "u64" => Some(8),
        _ => None,
    }
}

fn is_float_ty(ty: &str) -> bool {
    matches!(ty.trim(), "f32" | "float")
}

#[derive(Clone, Debug)]
struct DeclLine {
    line_idx: usize,
    indent: String,
    raw: String,
    sp_name: Option<String>,
    sp_off: Option<usize>,
    elem_ty: Option<String>,
    byte_size: Option<usize>,
}

fn parse_decl_line(line_idx: usize, line: &str) -> Option<DeclLine> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Stop scanning declarations at control flow, labels, or statements with '=' or '('.
    if trimmed.starts_with("if")
        || trimmed.starts_with("for")
        || trimmed.starts_with("while")
        || trimmed.starts_with("do")
        || trimmed.starts_with("switch")
        || trimmed.starts_with("return")
        || trimmed.starts_with("goto")
        || trimmed.contains('(')
        || trimmed.contains('=')
        || !trimmed.ends_with(';')
    {
        return None;
    }
    let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let arr_re = re(r"^([A-Za-z_][A-Za-z0-9_\s]*?)\s+(sp[0-9A-Fa-f]+)\s*\[\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\]\s*;$");
    let chars = cs(trimmed);
    if let Some(m) = arr_re.match_at(&chars, 0) {
        let ty = text(&chars, m[2].unwrap(), m[3].unwrap());
        let name = text(&chars, m[4].unwrap(), m[5].unwrap());
        let count_str = text(&chars, m[6].unwrap(), m[7].unwrap());
        let off = sp_offset(&name);
        let esz = elem_size(&ty);
        let count = parse_uint(&count_str);
        let bsz = esz.and_then(|e| count.map(|c| e * c));
        return Some(DeclLine {
            line_idx,
            indent,
            raw: line.to_string(),
            sp_name: Some(name),
            sp_off: off,
            elem_ty: Some(ty),
            byte_size: bsz,
        });
    }
    // Scalar `spXX` declaration (e.g. `u32 sp64;`, `int sp60;`, `void *sp48;`)
    let sp_scalar_re = re(r"^([A-Za-z_][A-Za-z0-9_\s]*?(?:\s+|\s*\*+\s*))(sp[0-9A-Fa-f]+)\s*;$");
    if let Some(m) = sp_scalar_re.match_at(&chars, 0) {
        let ty = text(&chars, m[2].unwrap(), m[3].unwrap());
        let name = text(&chars, m[4].unwrap(), m[5].unwrap());
        let off = sp_offset(&name);
        let bsz = if ty.contains('*') { Some(4) } else { elem_size(&ty) };
        if off.is_some() && bsz.is_some() {
            return Some(DeclLine {
                line_idx,
                indent,
                raw: line.to_string(),
                sp_name: Some(name),
                sp_off: off,
                elem_ty: Some(ty),
                byte_size: bsz,
            });
        }
    }
    // Non-array local declaration (e.g. `unsigned temp_v0;`, `s32 n;`, `void *temp_v0;`)
    let scalar_re = re(r"^([A-Za-z_][A-Za-z0-9_\s]*?(?:\s+|\s*\*+\s*))[A-Za-z_][A-Za-z0-9_]*\s*;$");
    if let Some(m) = scalar_re.match_at(&chars, 0) {
        let ty = text(&chars, m[2].unwrap(), m[3].unwrap());
        let bsz = if ty.contains('*') { Some(4) } else { elem_size(&ty).or(Some(4)) };
        return Some(DeclLine {
            line_idx,
            indent,
            raw: line.to_string(),
            sp_name: None,
            sp_off: None,
            elem_ty: None,
            byte_size: bsz,
        });
    }
    None
}

fn replace_tail_indexing(body: &str, tail_name: &str, base_name: &str, flat_1d: bool) -> String {
    let chars = cs(body);
    let pat = re(&format!(r"\b{}\s*\[", tail_name));
    let mut out = String::with_capacity(body.len() + 32);
    let mut last = 0;
    for m in finditer(&pat, &chars, 0, chars.len()) {
        let a = m[0].unwrap();
        let b = m[1].unwrap();
        out.extend(chars[last..a].iter());
        out.push_str(base_name);
        if flat_1d {
            // Find matching ']' for `[` at b - 1
            if let Some(close) = match_close(&chars, b - 1) {
                let idx_str = text(&chars, b, close);
                if let Some(n) = parse_uint(&idx_str) {
                    out.push_str(&format!("[{}]", 12 + n));
                    last = close + 1;
                    continue;
                }
                out.push_str(&format!("[12 + ({})]", idx_str.trim()));
                last = close + 1;
                continue;
            }
            out.push_str("[12 + ");
            last = b;
        } else {
            out.push_str("[3][");
            last = b;
        }
    }
    out.extend(chars[last..].iter());
    out
}

/// Try to stage the leading `if (<call_expr> <relop> <rhs>)` in `body_after_decls` into
/// `COND_LOCAL = <call_expr>;\n<indent>if (COND_LOCAL <relop> <rhs>)`.
fn stage_leading_if_call(body_after_decls: &str) -> Option<String> {
    let chars = cs(body_after_decls);
    let if_re = re(r"\bif\s*\(");
    let m = finditer(&if_re, &chars, 0, chars.len()).into_iter().next()?;
    let if_start = m[0].unwrap();
    // Ensure only whitespace/comments precede this `if`
    if body_after_decls[..if_start].chars().any(|c| !c.is_whitespace()) {
        return None;
    }
    let open = m[1].unwrap() - 1;
    let close = match_close(&chars, open)?;
    let cond_str = text(&chars, open + 1, close);
    // Find a top-level relational operator (`>`, `<`, `>=`, `<=`, `==`, `!=`) at paren depth 0
    let cond_chars = cs(&cond_str);
    let mut depth = 0i32;
    let mut op_pos: Option<(usize, usize)> = None;
    let mut i = 0;
    while i < cond_chars.len() {
        match cond_chars[i] {
            '(' => depth += 1,
            ')' => depth -= 1,
            '>' | '<' | '=' | '!' if depth == 0 => {
                if i + 1 < cond_chars.len() && cond_chars[i + 1] == '=' {
                    op_pos = Some((i, i + 2));
                    break;
                } else if cond_chars[i] == '>' || cond_chars[i] == '<' {
                    op_pos = Some((i, i + 1));
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let (op_a, op_b) = op_pos?;
    let lhs = cond_str[..op_a].trim();
    let op = &cond_str[op_a..op_b];
    let rhs = cond_str[op_b..].trim();
    // Require lhs to look like a function call `ident(...)`
    if !lhs.ends_with(')') || !lhs.contains('(') || lhs.contains('=') {
        return None;
    }
    // Indentation of the `if` line
    let line_start = body_after_decls[..if_start].rfind('\n').map_or(0, |p| p + 1);
    let indent = &body_after_decls[line_start..if_start];
    let mut out = String::with_capacity(body_after_decls.len() + 64);
    out.push_str(&body_after_decls[..if_start]);
    out.push_str(&format!("{COND_LOCAL} = {lhs};\n{indent}if ({COND_LOCAL} {op} {rhs})"));
    out.extend(chars[close + 1..].iter());
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body_text: String = source[part.opening + 1..part.end].iter().collect();
    let lines: Vec<&str> = body_text.split('\n').collect();

    // Parse leading local declaration lines (skipping blank lines and multi-line struct/union decls).
    let mut decls: Vec<DeclLine> = vec![];
    let mut last_decl_line = 0usize;
    let mut idx = 0usize;
    while idx < lines.len() {
        let line = lines[idx];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            idx += 1;
            continue;
        }
        if (trimmed.starts_with("struct ")
            || trimmed.starts_with("struct{")
            || trimmed.starts_with("union ")
            || trimmed.starts_with("union{"))
            && trimmed.contains('{')
        {
            let start_idx = idx;
            let mut depth = 0i32;
            let mut end_idx = None;
            while idx < lines.len() {
                for ch in lines[idx].chars() {
                    if ch == '{' {
                        depth += 1;
                    } else if ch == '}' {
                        depth -= 1;
                    }
                }
                if depth == 0 && lines[idx].trim_end().ends_with(';') {
                    end_idx = Some(idx);
                    break;
                }
                idx += 1;
            }
            let Some(e) = end_idx else { break };
            let raw = lines[start_idx..=e].join("\n");
            let indent: String = lines[start_idx]
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            // If this is a frame struct with a hex-offset field like `fA0`, preserve its sp offset.
            let field_off_re = re(r"\bf([0-9A-Fa-f]{2,3})\s*(?:\[|;)");
            let raw_chars = cs(&raw);
            let sp_off = finditer(&field_off_re, &raw_chars, 0, raw_chars.len())
                .into_iter()
                .filter_map(|m| usize::from_str_radix(&text(&raw_chars, m[2].unwrap(), m[3].unwrap()), 16).ok())
                .min();
            decls.push(DeclLine {
                line_idx: start_idx,
                indent,
                raw,
                sp_name: None,
                sp_off,
                elem_ty: None,
                byte_size: Some(4),
            });
            last_decl_line = e;
            idx = e + 1;
            continue;
        }
        if let Some(d) = parse_decl_line(idx, line) {
            last_decl_line = idx;
            decls.push(d);
            idx += 1;
        } else {
            break;
        }
    }
    if decls.len() < 2 {
        return vec![];
    }

    // Find a split 4x4 matrix pair: 32..60-byte `spLO` (including shrunk `char spLO[0x28]`) +
    // 12-byte float `spHI` with `HI == LO + 0x30`.
    let mut pair: Option<(usize, usize)> = None;
    for (i, d_lo) in decls.iter().enumerate() {
        let (Some(lo), Some(bsz_lo)) = (d_lo.sp_off, d_lo.byte_size) else { continue };
        if !(0x20..0x40).contains(&bsz_lo) {
            continue;
        }
        for (j, d_hi) in decls.iter().enumerate() {
            if i == j {
                continue;
            }
            let (Some(hi), Some(bsz_hi), Some(ty_hi)) = (d_hi.sp_off, d_hi.byte_size, d_hi.elem_ty.as_deref()) else {
                continue;
            };
            if hi == lo + 0x30 && bsz_hi == 0x0C && is_float_ty(ty_hi) {
                pair = Some((i, j));
                break;
            }
        }
        if pair.is_some() {
            break;
        }
    }
    let Some((lo_idx, hi_idx)) = pair else { return vec![] };

    let base_name = decls[lo_idx].sp_name.clone().unwrap();
    let tail_name = decls[hi_idx].sp_name.clone().unwrap();
    let base_off = decls[lo_idx].sp_off.unwrap();
    let base_indent = decls[lo_idx].indent.clone();
    let base_is_float = decls[lo_idx].elem_ty.as_deref().map(is_float_ty).unwrap_or(false);
    let merged_decl = if base_is_float {
        format!("{base_indent}f32 {base_name}[16];")
    } else {
        format!("{base_indent}f32 {base_name}[4][4];")
    };

    // Collect remaining declarations (dropping `hi_idx`, replacing `lo_idx` with `f32 spLO[4][4];` or `f32 spLO[16];`).
    // Keep non-spXX declarations anchored to the spXX declaration that follows them (or at the top/bottom).
    // Specifically: sort all `spXX` declarations descending by `sp_off`, and place each non-spXX
    // declaration directly before the same `spXX` offset it originally preceded (or at the top if before all).
    let mut sp_items: Vec<(usize, usize, String)> = vec![];
    let mut anchored_scalars: Vec<(Option<usize>, usize, String)> = vec![];
    for (idx, d) in decls.iter().enumerate() {
        if idx == hi_idx {
            continue;
        }
        if idx == lo_idx {
            sp_items.push((base_off, 0x40, merged_decl.clone()));
        } else if let Some(off) = d.sp_off {
            sp_items.push((off, d.byte_size.unwrap_or(4), d.raw.clone()));
        } else {
            // Find the next `spXX` declaration after `idx` (excluding `hi_idx`).
            let next_sp = decls[idx + 1..]
                .iter()
                .enumerate()
                .find_map(|(k, nd)| {
                    if idx + 1 + k == hi_idx {
                        None
                    } else {
                        nd.sp_off
                    }
                });
            anchored_scalars.push((next_sp, d.byte_size.unwrap_or(4), d.raw.clone()));
        }
    }
    sp_items.sort_by(|a, b| b.0.cmp(&a.0));

    // Check if there is a 4-byte gap right above `base_off + 0x40` (i.e. next higher `spXX` is at `base_off + 0x44`).
    let next_higher = sp_items
        .iter()
        .filter(|(off, _, _)| *off > base_off)
        .map(|(off, _, _)| *off)
        .min();
    let has_4byte_gap = next_higher == Some(base_off + 0x44);

    let rest_after_decls = if last_decl_line + 1 < lines.len() {
        lines[last_decl_line + 1..].join("\n")
    } else {
        String::new()
    };
    let rest_rewritten = replace_tail_indexing(&rest_after_decls, &tail_name, &base_name, base_is_float);

    let gap_before = |prev_off: Option<usize>, off: usize, bsz: usize, insert_cond_local: bool| -> usize {
        let Some(p_off) = prev_off else { return 0 };
        let end = off + bsz;
        if p_off <= end {
            return 0;
        }
        let anchored_bytes: usize = anchored_scalars
            .iter()
            .filter(|(a, _, _)| *a == Some(off))
            .map(|(_, sz, _)| *sz)
            .sum();
        let cond_bytes = if insert_cond_local && off == base_off { 4 } else { 0 };
        let rem = (p_off - end).saturating_sub(anchored_bytes + cond_bytes);
        if rem > 0 && rem % 4 == 0 && rem <= 0x20 {
            rem
        } else {
            0
        }
    };

    let has_extra_gap = {
        let mut prev_off: Option<usize> = None;
        let mut found = false;
        for (off, bsz, _) in &sp_items {
            let g = gap_before(prev_off, *off, *bsz, has_4byte_gap);
            if g > 0 {
                found = true;
                break;
            }
            prev_off = Some(*off);
        }
        found
    };

    let top_sp_off = sp_items.first().map(|(off, _, _)| *off);
    let has_leading_scalars = top_sp_off
        .map(|top| anchored_scalars.iter().any(|(a, _, _)| *a == Some(top)))
        .unwrap_or(false);

    let build_decls = |insert_cond_local: bool, fill_gaps: bool, sp_first: bool| -> String {
        let mut out_lines: Vec<String> = vec![];
        let mut prev_off: Option<usize> = None;
        // Any scalars anchored to None (after all spXX) go at the end; scalars anchored to an spXX go right before it
        // unless `sp_first` sinks all non-spXX scalars below the spXX block.
        for (off, bsz, raw) in &sp_items {
            if !sp_first {
                for (anchor, _, sraw) in &anchored_scalars {
                    if *anchor == Some(*off) {
                        out_lines.push(sraw.clone());
                    }
                }
            }
            if insert_cond_local && *off == base_off {
                out_lines.push(format!("{base_indent}s32 {COND_LOCAL};"));
            }
            if fill_gaps {
                let g = gap_before(prev_off, *off, *bsz, insert_cond_local);
                if g > 0 {
                    let pad_off = off + bsz;
                    let words = g / 4;
                    if words == 1 {
                        out_lines.push(format!("{base_indent}s32 __repair_pad_{pad_off:X};"));
                    } else {
                        out_lines.push(format!("{base_indent}s32 __repair_pad_{pad_off:X}[{words}];"));
                    }
                }
            }
            out_lines.push(raw.clone());
            prev_off = Some(*off);
        }
        for (anchor, _, sraw) in &anchored_scalars {
            if sp_first || anchor.is_none() {
                out_lines.push(sraw.clone());
            }
        }
        out_lines.join("\n")
    };

    let prefix: String = source[..part.opening + 1].iter().collect();
    let suffix: String = source[part.end..].iter().collect();

    let mut results: Vec<(Vec<char>, Vec<char>)> = vec![];

    // Variant 1: merged matrix + descending spXX order (without extra cond local or pads)
    let cand1 = format!("{prefix}\n{}\n{rest_rewritten}{suffix}", build_decls(false, false, false));
    let cand1_chars = cs(&cand1);
    if cand1_chars != source {
        results.push((cs(FAMILY), cand1_chars));
    }

    // Variant 1b: if non-spXX scalars precede the highest spXX local, sink them below all spXX locals so IDO
    // places the merged matrix at the top of the frame.
    if has_leading_scalars {
        let cand1b = format!("{prefix}\n{}\n{rest_rewritten}{suffix}", build_decls(false, false, true));
        let cand1b_chars = cs(&cand1b);
        if cand1b_chars != source && results.iter().all(|(_, r)| r != &cand1b_chars) {
            results.push((cs(FAMILY), cand1b_chars));
        }
    }

    // Variant 2: if there is a 4-byte gap immediately above the matrix and a leading `if (call(...) <op> rhs)`,
    // stage the condition call into `s32 __repair_cond_ret;` placed right above the matrix.
    let staged_rest = if has_4byte_gap && !body_text.contains(COND_LOCAL) {
        stage_leading_if_call(&rest_rewritten)
    } else {
        None
    };
    if let Some(ref staged) = staged_rest {
        let cand2 = format!("{prefix}\n{}\n{staged}{suffix}", build_decls(true, false, false));
        let cand2_chars = cs(&cand2);
        if cand2_chars != source && results.iter().all(|(_, r)| r != &cand2_chars) {
            results.push((cs(FAMILY), cand2_chars));
        }
    }

    // Variant 3: fill remaining 4-byte-aligned gaps between consecutive `spXX` locals with `s32 __repair_pad_<hex>`.
    if has_extra_gap && !body_text.contains("__repair_pad_") {
        let (use_cond, body_for_pad) = match staged_rest {
            Some(ref staged) => (true, staged.as_str()),
            None => (false, rest_rewritten.as_str()),
        };
        let cand3 = format!("{prefix}\n{}\n{body_for_pad}{suffix}", build_decls(use_cond, true, false));
        let cand3_chars = cs(&cand3);
        if cand3_chars != source && results.iter().all(|(_, r)| r != &cand3_chars) {
            results.push((cs(FAMILY), cand3_chars));
        }
    }

    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_stack_matrix_merge.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str, func: &str) -> Vec<String> {
        variants(&cs(src), &cs(func))
            .iter()
            .map(|v| v.1.iter().collect())
            .collect()
    }

    const SAMPLE: &str = "\
void f(void *arg0) {
    f32 sp98[2];
    f32 sp90[2];
    char spA0[0x8];
    f32 sp7C[3];
    char sp4C[0x30];
    unsigned temp_v0;
    f32 sp3C[3];

    if (g(arg0, spA0, sp98, sp90) > 0) {
        h(arg0, sp4C);
        sp3C[2] = sp7C[0];
        sp3C[1] = sp7C[1];
        sp3C[0] = sp7C[2];
        id(sp4C);
        sp7C[0] = sp3C[2];
        sp7C[1] = sp3C[1];
        sp7C[2] = sp3C[0];
    }
}
";

    #[test]
    fn merges_split_matrix_sorts_sp_decls_and_stages_gap_cond_local() {
        let v = all(SAMPLE, "f");
        assert_eq!(v.len(), 2, "{v:?}");
        // First child: merged matrix + descending spXX order, keeping temp_v0 before sp3C
        assert!(v[0].contains("    char spA0[0x8];\n    f32 sp98[2];\n    f32 sp90[2];\n    f32 sp4C[4][4];\n    unsigned temp_v0;\n    f32 sp3C[3];"), "{}", v[0]);
        assert!(v[0].contains("sp3C[2] = sp4C[3][0];"), "{}", v[0]);
        assert!(v[0].contains("sp4C[3][2] = sp3C[0];"), "{}", v[0]);
        assert!(!v[0].contains("sp7C"), "{}", v[0]);
        // Second child: also fills the 0x8C gap with `s32 __repair_cond_ret;`
        assert!(v[1].contains("    f32 sp90[2];\n    s32 __repair_cond_ret;\n    f32 sp4C[4][4];"), "{}", v[1]);
        assert!(v[1].contains("    __repair_cond_ret = g(arg0, spA0, sp98, sp90);\n    if (__repair_cond_ret > 0) {"), "{}", v[1]);
    }

    #[test]
    fn merges_padded_matrix_base_and_fills_lower_sp_gap() {
        let src = "\
void f(void *arg0) {
    char sp68[0x38];
    u32 sp64;
    int sp60;
    int sp5C;
    f32 sp98[3];
    f32 sp44[3];

    if (g(arg0, &sp64, &sp60, &sp5C) > 0) {
        h(arg0, sp68);
        sp44[2] = sp98[0];
        sp44[1] = sp98[1];
        sp44[0] = sp98[2];
        id(sp68);
        sp98[0] = sp44[2];
        sp98[1] = sp44[1];
        sp98[2] = sp44[0];
    }
}
";
        let v = all(src, "f");
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(v[0].contains("    f32 sp68[4][4];\n    u32 sp64;\n    int sp60;\n    int sp5C;\n    f32 sp44[3];"), "{}", v[0]);
        assert!(v[1].contains("    f32 sp68[4][4];\n    u32 sp64;\n    int sp60;\n    int sp5C;\n    s32 __repair_pad_50[3];\n    f32 sp44[3];"), "{}", v[1]);
        assert!(v[1].contains("sp44[2] = sp68[3][0];"), "{}", v[1]);
        assert!(v[1].contains("sp68[3][2] = sp44[0];"), "{}", v[1]);
        assert!(!v[1].contains("sp98"), "{}", v[1]);
    }

    #[test]
    fn merges_float_1d_split_matrix_and_sinks_leading_scalars() {
        let src = "\
void math_mtx4Identity(f32 *);
void f(u8 *arg0) {
    s32 var_t0;
    void *temp_v0;
    f32 sp58[3];
    f32 sp28[12];
    u8 *temp_v1_2;

    math_mtx4Identity(sp28);
    sp58[0] = *(f32 *)(arg0 + 0x7E8);
    sp58[1] = *(f32 *)(arg0 + 0x7EC);
    sp58[2] = *(f32 *)(arg0 + 0x7F0);
}
";
        let v = all(src, "f");
        assert_eq!(v.len(), 2, "{v:?}");
        // Flat 1D f32 sp28[16] keeps math_mtx4Identity(sp28) type-valid without a cast
        assert!(v[0].contains("    f32 sp28[16];"), "{}", v[0]);
        assert!(v[0].contains("    sp28[12] = *(f32 *)(arg0 + 0x7E8);"), "{}", v[0]);
        assert!(v[0].contains("    sp28[14] = *(f32 *)(arg0 + 0x7F0);"), "{}", v[0]);
        assert!(!v[0].contains("sp58"), "{}", v[0]);
        // Second child also sinks leading non-spXX scalars below sp28[16]
        assert!(v[1].contains("    f32 sp28[16];\n    s32 var_t0;\n    void *temp_v0;\n    u8 *temp_v1_2;"), "{}", v[1]);
    }

    #[test]
    fn merges_shrunk_matrix_after_leading_frame_struct() {
        let src = "\
void f(void *arg0_in) {
    struct {
        s32 fA0;
    } __repair_frame;
    void *arg0;
    f32 sp3C;
    f32 sp40;
    f32 sp44;
    s32 sp48;
    f32 sp90[2];
    f32 sp7C[3];
    f32 sp98[2];
    char sp4C[0x28];
    arg0 = arg0_in;

    if (g(arg0, &__repair_frame, sp98, sp90) > 0) {
        h(arg0, sp4C);
        sp44 = sp7C[0];
        sp40 = sp7C[1];
        sp3C = sp7C[2];
        id(sp4C);
        sp7C[0] = sp44;
        sp7C[1] = sp40;
        sp7C[2] = sp3C;
    }
}
";
        let v = all(src, "f");
        assert!(!v.is_empty(), "expected variants for shrunk char sp4C[0x28] after __repair_frame");
        assert!(v[0].contains("    f32 sp4C[4][4];"), "{}", v[0]);
        assert!(v[0].contains("sp44 = sp4C[3][0];"), "{}", v[0]);
        assert!(v[0].contains("sp4C[3][2] = sp3C;"), "{}", v[0]);
        assert!(!v[0].contains("sp7C"), "{}", v[0]);
    }

    #[test]
    fn skips_when_offsets_do_not_form_split_4x4_matrix() {
        let src = "\
void f(void) {
    char sp4C[0x30];
    f32 sp80[3];
    sp80[0] = 1.0f;
}
";
        assert!(all(src, "f").is_empty());
    }
}
