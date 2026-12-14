//! Drop a redundant narrow integer cast immediately inside a narrower bitmask.
//!
//! For any two's-complement integer `x` and positive mask `M`, `((T) x) & M` is
//! identical to `x & M` whenever `M` fits within `T`'s bit width (`M <= 0xFF`
//! for 8-bit `T`, `M <= 0xFFFF` for 16-bit `T`), whether `T` is signed or
//! unsigned. Spurious narrow casts left by m2c or earlier search steps (such as
//! `((unsigned short) ((s32) (f * 4.0f))) & 0xFFF`) emit no extra mask
//! instructions on IDO 7.1 `-O2`, yet still create an extra ucode conversion
//! node that shifts temporary register allocation across the enclosing
//! expression.
//!
//! Case: `aero-fighters-assaul` `func_80222B90` (IDO 7.1 `-O2`, 75 insns):
//! dropping `(unsigned short)` before `& 0xFFF` drops saved best 70 -> 40, and
//! stripping the trailing `do { temp = ...; gDrawRectLeft = temp; } while (0);`
//! closes 40 -> 0.

use super::aero_text::text;
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "masked_narrow_cast_drop";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["any"],
    directives: false,
    sdk: false,
};

fn narrow_cast_max_mask(ty: &str) -> Option<u64> {
    let norm: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    match norm.as_str() {
        "u8" | "s8" | "char" | "unsigned char" | "signed char" => Some(0xFF),
        "u16"
        | "s16"
        | "short"
        | "unsigned short"
        | "signed short"
        | "short int"
        | "unsigned short int"
        | "signed short int" => Some(0xFFFF),
        _ => None,
    }
}

fn parse_positive_mask(clean: &[char], from: usize, to: usize) -> Option<u64> {
    let mut i = from;
    while i < to && clean[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= to || !clean[i].is_ascii_digit() {
        return None;
    }
    let start = i;
    while i < to && (clean[i].is_ascii_alphanumeric() || clean[i] == '_') {
        i += 1;
    }
    let raw = text(clean, start, i);
    let trimmed = raw.trim_end_matches(|c: char| matches!(c, 'u' | 'U' | 'l' | 'L'));
    let val = if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()?
    } else if trimmed.starts_with('0') && trimmed.len() > 1 {
        u64::from_str_radix(&trimmed[1..], 8).ok()?
    } else {
        trimmed.parse::<u64>().ok()?
    };
    if val == 0 || val > 0xFFFF {
        return None;
    }
    // Ensure the mask literal is not immediately followed by a higher-precedence
    // operator that binds tighter than `&` (e.g. `& 0xFF << 8` or `& 0xFF + 1`).
    let mut j = i;
    while j < to && clean[j].is_ascii_whitespace() {
        j += 1;
    }
    if j < to {
        let next = clean[j];
        if matches!(next, '*' | '/' | '%' | '+' | '-' | '<' | '>') {
            // Allow `<=`, `>=`? No, shifts `<<`/`>>` bind tighter than `&`,
            // while relational `<`/`>` bind looser, but conservatively reject `<`/`>`
            // only if it's `<<` or `>>`.
            if matches!(next, '<' | '>') {
                if j + 1 < to && clean[j + 1] == next {
                    return None;
                }
            } else {
                return None;
            }
        }
    }
    Some(val)
}

fn find_matching_open_paren(chars: &[char], close_idx: usize, min_idx: usize) -> Option<usize> {
    if chars[close_idx] != ')' {
        return None;
    }
    let mut depth = 0usize;
    let mut i = close_idx;
    loop {
        match chars[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        if i == min_idx {
            return None;
        }
        i -= 1;
    }
}

fn find_matching_close_paren(chars: &[char], open_idx: usize, max_idx: usize) -> Option<usize> {
    if open_idx >= max_idx || chars[open_idx] != '(' {
        return None;
    }
    let mut depth = 0usize;
    for (i, &c) in chars.iter().enumerate().take(max_idx).skip(open_idx) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Returns true if `expr` has no top-level binary/ternary/comma operators,
/// meaning a leading `(T)` cast applies to the entire `expr` (not just a prefix).
fn is_single_cast_operand(chars: &[char], from: usize, to: usize) -> bool {
    let mut i = from;
    while i < to && chars[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= to {
        return false;
    }
    // Skip any prefix unary operators (`+`, `-`, `~`, `!`, `*`, `&`, or chained casts `(T)`).
    loop {
        while i < to && chars[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= to {
            return false;
        }
        if matches!(chars[i], '+' | '-' | '~' | '!' | '*' | '&') {
            i += 1;
            continue;
        }
        if chars[i] == '(' {
            let Some(close) = find_matching_close_paren(chars, i, to) else {
                return false;
            };
            // Check if anything non-whitespace follows this parenthesised group.
            let mut k = close + 1;
            while k < to && chars[k].is_ascii_whitespace() {
                k += 1;
            }
            if k < to
                && (chars[k].is_ascii_alphanumeric()
                    || matches!(chars[k], '_' | '(' | '+' | '-' | '~' | '!' | '*' | '&'))
            {
                // Looks like a chained cast `(T2) <operand>` if the next token starts an operand
                // (not a postfix `.`, `->`, `[`).
                if !matches!(chars[k], '+' | '-' | '*' | '&')
                    || (chars[k] == '-' && k + 1 < to && chars[k + 1] != '>')
                {
                    i = k;
                    continue;
                }
            }
        }
        break;
    }

    // Walk the rest at paren/bracket depth 0; reject any binary/ternary/comma operator.
    let mut depth = 0usize;
    let mut j = i;
    while j < to {
        match chars[j] {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
            }
            '-' if depth == 0 => {
                if j + 1 < to && chars[j + 1] == '>' {
                    j += 2;
                    continue;
                }
                return false;
            }
            '+' | '*' | '/' | '%' | '&' | '|' | '^' | '<' | '>' | '=' | '?' | ':' | ','
                if depth == 0 =>
            {
                return false;
            }
            _ => {}
        }
        j += 1;
    }
    depth == 0
}

/// Given the span `(lo, hi)` of the LHS expression immediately before `& M`,
/// find a redundant outermost narrow cast `(T)` whose width covers `mask`,
/// returning the char span `(cast_start, cast_end)` to delete.
fn find_redundant_cast_span(
    clean: &[char],
    mut lo: usize,
    mut hi: usize,
    mask: u64,
) -> Option<(usize, usize)> {
    loop {
        while lo < hi && clean[lo].is_ascii_whitespace() {
            lo += 1;
        }
        while hi > lo && clean[hi - 1].is_ascii_whitespace() {
            hi -= 1;
        }
        if lo >= hi {
            return None;
        }
        // Unwrap enclosing matching parens if they wrap the whole `(lo..hi)`.
        if clean[lo] == '(' && clean[hi - 1] == ')' {
            if let Some(close) = find_matching_close_paren(clean, lo, hi) {
                if close == hi - 1 {
                    lo += 1;
                    hi -= 1;
                    continue;
                }
            }
        }
        break;
    }

    if clean[lo] != '(' {
        return None;
    }
    let close = find_matching_close_paren(clean, lo, hi)?;
    let ty = text(clean, lo + 1, close);
    let max_mask = narrow_cast_max_mask(&ty)?;
    if mask > max_mask {
        return None;
    }
    let mut expr_start = close + 1;
    while expr_start < hi && clean[expr_start].is_ascii_whitespace() {
        expr_start += 1;
    }
    if !is_single_cast_operand(clean, expr_start, hi) {
        return None;
    }
    Some((lo, expr_start))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut spans: Vec<(usize, usize)> = Vec::new();

    let mut i = part.opening;
    while i < part.end {
        if clean[i] == '&' {
            let prev_is_amp = i > part.opening && clean[i - 1] == '&';
            let next_is_amp_or_eq = i + 1 < part.end && matches!(clean[i + 1], '&' | '=');
            if !prev_is_amp && !next_is_amp_or_eq {
                if let Some(mask) = parse_positive_mask(clean, i + 1, part.end) {
                    // Find the end of the LHS before `&`.
                    let mut lhs_end = i;
                    while lhs_end > part.opening && clean[lhs_end - 1].is_ascii_whitespace() {
                        lhs_end -= 1;
                    }
                    if lhs_end > part.opening && clean[lhs_end - 1] == ')' {
                        if let Some(lhs_start) =
                            find_matching_open_paren(clean, lhs_end - 1, part.opening)
                        {
                            if let Some((c_lo, c_hi)) =
                                find_redundant_cast_span(clean, lhs_start, lhs_end, mask)
                            {
                                if source[c_lo..c_hi] == clean[c_lo..c_hi]
                                    && !spans.contains(&(c_lo, c_hi))
                                {
                                    spans.push((c_lo, c_hi));
                                }
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }

    if spans.is_empty() {
        return vec![];
    }

    let mut out = Vec::new();
    for &(lo, hi) in spans.iter().take(8) {
        out.push((cs(FAMILY), edit(source, &[(lo, hi, vec![])])));
    }
    if spans.len() >= 2 {
        let all_edits: Vec<(usize, usize, Text)> =
            spans.iter().take(8).map(|&(lo, hi)| (lo, hi, vec![])).collect();
        out.push((cs(FAMILY), edit(source, &all_edits)));
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "masked_narrow_cast_drop.variants" {
        return None;
    }
    let [source, name] = args else { return None };
    Some(list(
        &variants(&text(source), &text(name)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"))
            .into_iter()
            .map(|(fam, child)| {
                assert_eq!(fam, cs(FAMILY));
                child.into_iter().collect()
            })
            .collect()
    }

    #[test]
    fn drops_redundant_unsigned_short_cast_before_12bit_mask() {
        let source = "void f(s32 x) {\n    s32 y = ((((unsigned short) ((s32) (((f32) x) * 4.0f))) & 0xFFF) << 0xC);\n}\n";
        let expected = "void f(s32 x) {\n    s32 y = (((((s32) (((f32) x) * 4.0f))) & 0xFFF) << 0xC);\n}\n";
        assert_eq!(run(source), vec![expected.to_string()]);
    }

    #[test]
    fn drops_8bit_and_16bit_casts_and_emits_combined_child() {
        let source = "s32 f(s32 a, s32 b) {\n    return (((u8) a) & 0x7F) | (((s16) b) & 0xFFFF);\n}\n";
        let out = run(source);
        assert_eq!(out.len(), 3);
        assert_eq!(
            out[0],
            "s32 f(s32 a, s32 b) {\n    return ((a) & 0x7F) | (((s16) b) & 0xFFFF);\n}\n"
        );
        assert_eq!(
            out[1],
            "s32 f(s32 a, s32 b) {\n    return (((u8) a) & 0x7F) | ((b) & 0xFFFF);\n}\n"
        );
        assert_eq!(
            out[2],
            "s32 f(s32 a, s32 b) {\n    return ((a) & 0x7F) | ((b) & 0xFFFF);\n}\n"
        );
    }

    #[test]
    fn skips_when_mask_exceeds_cast_width() {
        let source = "s32 f(s32 a) {\n    return ((u8) a) & 0x1FF;\n}\n";
        assert!(run(source).is_empty());
        let source2 = "s32 f(s32 a) {\n    return ((u16) a) & 0x1FFFF;\n}\n";
        assert!(run(source2).is_empty());
    }

    #[test]
    fn skips_non_outermost_cast_and_logical_and() {
        let source = "s32 f(s32 a, s32 b) {\n    return ((u16) a + b) & 0xFFF;\n}\n";
        assert!(run(source).is_empty());
        let source2 = "s32 f(s32 a) {\n    return ((u8) a) && 0xFF;\n}\n";
        assert!(run(source2).is_empty());
        let source3 = "s32 f(s32 a) {\n    return ((u8) a) & 0xFF << 4;\n}\n";
        assert!(run(source3).is_empty());
    }
}
