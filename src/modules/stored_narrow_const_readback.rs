//! Rust-only repair: a narrow field stored with a literal constant immediately followed by a second store of the same
//! constant, rewritten as a read-back from the just-stored field (and, when the field cast is signed `s8 *`/`s16 *`,
//! widened to `u8 *`/`u16 *` together with the read-back).
//!
//! Under IDO 7.1 `-O2`, storing a small non-negative constant into an unsigned byte field and then copying that field
//! to a global (`M2C_FIELD(arg0, u8 *, 0x86) = 6; D_8032AA84 = M2C_FIELD(arg0, u8 *, 0x86);`) lets CSE forward the
//! constant across both stores while keeping the temporary register numbering and delay-slot hoisting that m2c's
//! duplicate-literal form (`M2C_FIELD(arg0, s8 *, 0x86) = 6; (*__base_D_8032AA84) = 6;`) misses. On an N64
//! `aero-fighters-assaul` state handler (`func_802CCD30`, 70 insns, `ido-7.1 -O2`), each half alone regressed
//! (150 -> 260 read-back with `s8 *`, 150 -> 220 `u8 *` with duplicate literals), while both together across both
//! switch arms matched directly (150 -> 0).
use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stored_narrow_const_readback",
    families: &["stored_narrow_const_readback"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "stored_narrow_const_readback";
const LIMIT: usize = 8;

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_')
        && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// Parse a non-negative integer literal (decimal or `0x...`, optional `u`/`U`/`l`/`L` suffix).
fn parse_uint_literal(s: &str) -> Option<u64> {
    let t = s.trim().trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
    if t.is_empty() {
        return None;
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else if t.chars().all(|c| c.is_ascii_digit()) {
        t.parse::<u64>().ok()
    } else {
        None
    }
}

/// Split a single trimmed statement `lhs = rhs;` at its top-level `=`.
fn split_assignment(stmt: &str) -> Option<(&str, &str)> {
    let body = stmt.trim().strip_suffix(';')?;
    let bytes = body.as_bytes();
    let mut depth = 0i32;
    for i in 0..bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { bytes[i - 1] } else { b' ' };
                let next = if i + 1 < bytes.len() { bytes[i + 1] } else { b' ' };
                if next == b'=' || b"=!<>+-*/%&|^".contains(&prev) {
                    return None;
                }
                let lhs = body[..i].trim();
                let rhs = body[i + 1..].trim();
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

fn is_field_lhs(lhs: &str) -> bool {
    !is_ident(lhs)
        && !lhs.contains('{')
        && !lhs.contains('}')
        && (lhs.starts_with("M2C_FIELD(")
            || lhs.starts_with("M2C_FIELD ")
            || lhs.contains("->")
            || lhs.starts_with('*')
            || lhs.starts_with("(*"))
}

fn is_store_lhs(lhs: &str) -> bool {
    if lhs.is_empty() || lhs.contains('{') || lhs.contains('}') {
        return false;
    }
    let first_word = lhs.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("");
    if matches!(
        first_word,
        "return" | "if" | "else" | "for" | "while" | "do" | "switch" | "case" | "goto"
            | "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "f32" | "f64"
            | "char" | "short" | "int" | "long" | "unsigned" | "signed" | "const" | "volatile" | "static" | "struct"
    ) {
        return false;
    }
    is_ident(lhs) || is_field_lhs(lhs) || lhs.contains('[')
}

/// If `lhs` is a signed narrow field expression (`M2C_FIELD(..., s8 *, ...)` / `s16 *`, or
/// outer `*(s8 *)...` / `(*(s8 *)...)`), return its unsigned version (`u8 *` / `u16 *`) when `val` fits.
fn unsigned_narrow_field(lhs: &str, val: u64) -> Option<String> {
    if lhs.starts_with("M2C_FIELD") {
        // M2C_FIELD(expr, s8 *, off) -> replace the type argument's s8/s16.
        let comma1 = lhs.find(',')?;
        let rest = &lhs[comma1 + 1..];
        let comma2 = rest.find(',')?;
        let ty = &rest[..comma2];
        if val <= 0xFF && ty.contains("s8") {
            let new_ty = ty.replacen("s8", "u8", 1);
            return Some(format!("{}{}{}", &lhs[..comma1 + 1], new_ty, &rest[comma2..]));
        }
        if val <= 0xFFFF && ty.contains("s16") {
            let new_ty = ty.replacen("s16", "u16", 1);
            return Some(format!("{}{}{}", &lhs[..comma1 + 1], new_ty, &rest[comma2..]));
        }
        return None;
    }
    // Outer dereference cast: `*(s8 *)...` or `(*(s8 *)...)`
    let star = lhs.find('*')?;
    let after_star = &lhs[star + 1..];
    let lparen = after_star.find('(')?;
    if !after_star[..lparen].trim().is_empty() {
        return None;
    }
    let after_lparen = &after_star[lparen + 1..];
    let rparen = after_lparen.find(')')?;
    let cast_inner = &after_lparen[..rparen];
    if !cast_inner.contains('*') {
        return None;
    }
    let prefix_len = star + 1 + lparen + 1;
    if val <= 0xFF && cast_inner.contains("s8") {
        let new_cast = cast_inner.replacen("s8", "u8", 1);
        return Some(format!("{}{}{}", &lhs[..prefix_len], new_cast, &after_lparen[rparen..]));
    }
    if val <= 0xFFFF && cast_inner.contains("s16") {
        let new_cast = cast_inner.replacen("s16", "u16", 1);
        return Some(format!("{}{}{}", &lhs[..prefix_len], new_cast, &after_lparen[rparen..]));
    }
    None
}

struct PairHit {
    line1: usize,
    line2: usize,
    lhs1: String,
    lhs1_unsigned: Option<String>,
    lhs2: String,
    val_text: String,
}

fn find_pairs(clean_lines: &[String], src_lines: &[String], start_line: usize, end_line: usize) -> Vec<PairHit> {
    let mut hits = Vec::new();
    let mut i = start_line;
    while i + 1 < end_line {
        let c1 = clean_lines[i].trim();
        let c2 = clean_lines[i + 1].trim();
        if let (Some((lhs1_c, rhs1_c)), Some((lhs2_c, rhs2_c))) = (split_assignment(c1), split_assignment(c2)) {
            if let (Some(v1), Some(v2)) = (parse_uint_literal(rhs1_c), parse_uint_literal(rhs2_c)) {
                if v1 == v2 && is_field_lhs(lhs1_c) && is_store_lhs(lhs2_c) && lhs1_c != lhs2_c {
                    if let (Some((lhs1_s, _)), Some((lhs2_s, rhs2_s))) =
                        (split_assignment(src_lines[i].trim()), split_assignment(src_lines[i + 1].trim()))
                    {
                        hits.push(PairHit {
                            line1: i,
                            line2: i + 1,
                            lhs1_unsigned: unsigned_narrow_field(lhs1_s, v1),
                            lhs1: lhs1_s.to_string(),
                            lhs2: lhs2_s.to_string(),
                            val_text: rhs2_s.to_string(),
                        });
                        i += 2;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    hits
}

fn apply_hits(src_lines: &[String], hits: &[&PairHit], use_unsigned: bool) -> Text {
    let mut lines = src_lines.to_vec();
    for h in hits {
        let field_expr = if use_unsigned {
            h.lhs1_unsigned.as_deref().unwrap_or(&h.lhs1)
        } else {
            &h.lhs1
        };
        if use_unsigned && h.lhs1_unsigned.is_some() {
            lines[h.line1] = lines[h.line1].replacen(&h.lhs1, field_expr, 1);
        }
        // Replace the trailing `= <val>;` on line2 with `= <field_expr>;`.
        let indent_len = lines[h.line2].len() - lines[h.line2].trim_start().len();
        let indent = &lines[h.line2][..indent_len];
        let trimmed = lines[h.line2].trim_start();
        let tail = trimmed
            .find(';')
            .map(|semi| &trimmed[semi + 1..])
            .unwrap_or("");
        let _ = &h.val_text;
        lines[h.line2] = format!("{indent}{} = {field_expr};{tail}", h.lhs2);
    }
    cs(&lines.join("\n"))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let src_text: String = source.iter().collect();
    let clean_text: String = clean.iter().collect();
    let src_lines: Vec<String> = src_text.split('\n').map(str::to_string).collect();
    let clean_lines: Vec<String> = clean_text.split('\n').map(str::to_string).collect();
    if src_lines.len() != clean_lines.len() {
        return vec![];
    }
    let start_line = source[..s0.min(source.len())].iter().filter(|&&c| c == '\n').count();
    let end_line = source[..s1.min(source.len())].iter().filter(|&&c| c == '\n').count() + 1;
    let end_line = end_line.min(src_lines.len());

    let hits = find_pairs(&clean_lines, &src_lines, start_line, end_line);
    if hits.is_empty() {
        return vec![];
    }

    let mut out: Vec<Text> = Vec::new();
    let push_unique = |out: &mut Vec<Text>, cand: Text| {
        if cand != source && !out.contains(&cand) {
            out.push(cand);
        }
    };

    let all: Vec<&PairHit> = hits.iter().collect();
    let has_unsigned = hits.iter().any(|h| h.lhs1_unsigned.is_some());
    if has_unsigned {
        push_unique(&mut out, apply_hits(&src_lines, &all, true));
    }
    push_unique(&mut out, apply_hits(&src_lines, &all, false));

    if hits.len() > 1 {
        for h in &hits {
            if h.lhs1_unsigned.is_some() {
                push_unique(&mut out, apply_hits(&src_lines, &[h], true));
            }
            push_unique(&mut out, apply_hits(&src_lines, &[h], false));
            if out.len() >= LIMIT {
                break;
            }
        }
    }

    out.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_narrow_const_readback.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_str(t: &[char]) -> String {
        t.iter().collect()
    }

    #[test]
    fn rewrites_signed_m2c_field_const_pair_to_unsigned_readback() {
        let src = cs(
            "u8 func_802CCD30(void *arg0) {\n\
             \x20   switch (M2C_FIELD(arg0, u8 *, 0x1B)) {\n\
             \x20   case 0:\n\
             \x20       D_8032AA80 = 0xE;\n\
             \x20       M2C_FIELD(arg0, s8 *, 0x86) = 6;\n\
             \x20       (*__base_D_8032AA84) = 6;\n\
             \x20       break;\n\
             \x20   case 1:\n\
             \x20       D_8032AA80 = 0xE;\n\
             \x20       M2C_FIELD(arg0, s8 *, 0x86) = 7;\n\
             \x20       (*D_8032AA84) = 7;\n\
             \x20       break;\n\
             \x20   }\n\
             }\n",
        );
        let res = variants(&src, &cs("func_802CCD30"));
        assert!(!res.is_empty());
        assert_eq!(to_str(&res[0].0), FAMILY);
        let first = to_str(&res[0].1);
        assert!(first.contains("M2C_FIELD(arg0, u8 *, 0x86) = 6;"));
        assert!(first.contains("(*__base_D_8032AA84) = M2C_FIELD(arg0, u8 *, 0x86);"));
        assert!(first.contains("M2C_FIELD(arg0, u8 *, 0x86) = 7;"));
        assert!(first.contains("(*D_8032AA84) = M2C_FIELD(arg0, u8 *, 0x86);"));
        // Also emits the plain s8 read-back variant.
        assert!(res.iter().any(|(_, t)| {
            let s = to_str(t);
            s.contains("M2C_FIELD(arg0, s8 *, 0x86) = 6;")
                && s.contains("(*__base_D_8032AA84) = M2C_FIELD(arg0, s8 *, 0x86);")
        }));
    }

    #[test]
    fn rewrites_raw_deref_cast_preserving_address_arithmetic() {
        let src = cs(
            "void f(void *arg0) {\n\
             \x20   (*(s8 *)((s8 *)arg0 + 0x86)) = 6;\n\
             \x20   g_out = 6;\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(!res.is_empty());
        let first = to_str(&res[0].1);
        assert!(first.contains("(*(u8 *)((s8 *)arg0 + 0x86)) = 6;"));
        assert!(first.contains("g_out = (*(u8 *)((s8 *)arg0 + 0x86));"));
    }

    #[test]
    fn ignores_mismatched_constants_and_plain_locals() {
        let src = cs(
            "void f(void *arg0) {\n\
             \x20   s32 x;\n\
             \x20   x = 6;\n\
             \x20   g_out = 6;\n\
             \x20   M2C_FIELD(arg0, s8 *, 0x86) = 6;\n\
             \x20   g_out = 7;\n\
             }\n",
        );
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
