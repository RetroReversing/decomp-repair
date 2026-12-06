//! nested_single_bit_return: rewrite a guarded single-bit return (`if (cond) { return (expr & 1); } return 0;`)
//! into a nested branch returning `1` (`if (cond) { if (expr & 1) { return 1; } } return 0;`), plus the
//! conjoined `&&` form when the guard body has no preceding statements.
//!
//! Evidence: `isPakPlugged` in an N64 title (`gcc-2.7.2-kmc -G0 -mips3 -mgp32 -mfp32 -O2 -g`).
//! Written as `if (osPfsIsPlug(&gPadMesgQueue, &sp10) == 0) { return sp10 & 1; } return 0;`, GCC 2.7.2 KMC
//! emitted `bnez $v0, .L; move $v0, $zero` (score 105). Rewritten as
//! `if (osPfsIsPlug(&gPadMesgQueue, &sp10) == 0) { if (sp10 & 1) { return 1; } } return 0;`, it emitted
//! `move $v1, $v0; bnez $v1, .L; move $v0, $zero` while still folding `lbu $v0; andi $v0, 1` (score 0).

use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "nested_single_bit_return";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// Strip balanced outer parentheses from `e`.
fn strip_outer(e: &str) -> String {
    let c: Vec<char> = e.trim().chars().collect();
    if c.len() < 2 || c[0] != '(' || c[c.len() - 1] != ')' {
        return e.trim().to_string();
    }
    let mut depth = 0i32;
    for (i, &ch) in c.iter().enumerate() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && i != c.len() - 1 {
                    return e.trim().to_string();
                }
            }
            _ => {}
        }
    }
    strip_outer(&c[1..c.len() - 1].iter().collect::<String>())
}

/// Strip an optional leading integer cast `(s32)`, `(u32)`, `(u8)`, `(int)`, etc. from `e`.
fn strip_leading_int_cast(e: &str) -> String {
    let trimmed = strip_outer(e);
    let Some(rest) = trimmed.strip_prefix('(') else {
        return trimmed;
    };
    let Some(close) = rest.find(')') else {
        return trimmed;
    };
    let ty = rest[..close].split_whitespace().collect::<Vec<_>>().join(" ");
    let is_int_type = matches!(
        ty.as_str(),
        "s8" | "u8"
            | "s16"
            | "u16"
            | "s32"
            | "u32"
            | "int"
            | "unsigned"
            | "unsigned int"
            | "signed"
            | "signed int"
            | "short"
            | "unsigned short"
            | "signed short"
            | "char"
            | "unsigned char"
            | "signed char"
            | "long"
            | "unsigned long"
            | "signed long"
    );
    if !is_int_type {
        return trimmed;
    }
    let after = rest[close + 1..].trim();
    if after.is_empty() {
        return trimmed;
    }
    strip_outer(after)
}

/// True if `tok` (after stripping outer parens) is the integer literal `1` (decimal or hex, optional u/U/l/L suffixes).
fn is_literal_one(tok: &str) -> bool {
    let s = strip_outer(tok);
    let s = s.trim_end_matches(|c: char| matches!(c, 'u' | 'U' | 'l' | 'L'));
    if s == "1" {
        return true;
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return !hex.is_empty() && u64::from_str_radix(hex, 16) == Ok(1);
    }
    false
}

/// If `raw` is a single-bit mask expression guaranteed to evaluate to `0` or `1` (such as `expr & 1`, `(expr & 1)`,
/// `(s32)(expr & 1)`, `(expr >> k) & 1`, or `1 & expr`), return the cleaned inner expression to use as an `if` condition.
fn single_bit_expr(raw: &str) -> Option<String> {
    let expr = strip_leading_int_cast(raw);
    let chars: Vec<char> = expr.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let mut depth = 0i32;
    let mut amp_positions = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            _ if depth != 0 => {}
            // Lower-precedence or non-bitmask operators at top level mean the result is not guaranteed in {0, 1}.
            '?' | ':' | ',' | '|' | '^' => return None,
            '=' if next != Some('=') && (i == 0 || !matches!(chars[i - 1], '!' | '<' | '>' | '=')) => {
                return None;
            }
            '&' if next == Some('&') => return None,
            '&' => amp_positions.push(i),
            _ => {}
        }
        i += 1;
    }
    if depth != 0 || amp_positions.is_empty() {
        return None;
    }
    // Check if any top-level `&` masks with literal `1` (right-hand or left-hand operand).
    let last_amp = *amp_positions.last()?;
    let rhs: String = chars[last_amp + 1..].iter().collect();
    let lhs: String = chars[..last_amp].iter().collect();
    if lhs.trim().is_empty() || rhs.trim().is_empty() {
        return None;
    }
    if is_literal_one(&rhs) {
        return Some(expr);
    }
    let first_amp = amp_positions[0];
    let first_lhs: String = chars[..first_amp].iter().collect();
    let first_rhs: String = chars[first_amp + 1..].iter().collect();
    if !first_rhs.trim().is_empty() && is_literal_one(&first_lhs) {
        return Some(expr);
    }
    None
}

fn needs_parens(g: &str) -> bool {
    let chars: Vec<char> = g.chars().collect();
    let mut depth = 0i32;
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth != 0 => {}
            '?' | ',' => return true,
            '|' if chars.get(i + 1) == Some(&'|') => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

fn push_unique(out: &mut Vec<(Vec<char>, Vec<char>)>, source: &[char], start: usize, end: usize, replacement: &str) {
    let mut candidate = Vec::with_capacity(source.len() + 48);
    candidate.extend_from_slice(&source[..start]);
    candidate.extend(replacement.chars());
    candidate.extend_from_slice(&source[end..]);
    if candidate != source && !out.iter().any(|(_, t)| *t == candidate) {
        out.push((cs(FAMILY), candidate));
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let (region_start, region_end) = if !name.is_empty() {
        match view(source, name) {
            Some(part) => (part.opening, part.end),
            None => (0, source.len()),
        }
    } else {
        (0, source.len())
    };

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();

    // 1. Braced `if (cond) { return <expr & 1>; } return 0;`
    let braced = re_m(
        r"^([ \t]*)if\s*\(([^{};\n]+)\)\s*\{\s*return\s+([^;{}\n]+);\s*\}\s*\n[ \t]*return\s+(0|FALSE|false)\s*;",
    );
    for m in finditer(&braced, source, region_start, region_end) {
        let (Some(start), Some(end)) = (m[0], m[1]) else { continue };
        let indent: String = group(source, &m, 1).iter().collect();
        let guard: String = group(source, &m, 2).iter().collect::<String>().trim().to_string();
        let value: String = group(source, &m, 3).iter().collect();
        let zero: String = group(source, &m, 4).iter().collect();
        let Some(inner) = single_bit_expr(&value) else { continue };
        let one = if zero == "0" { "1" } else if zero == "FALSE" { "TRUE" } else { "true" };

        let nested = format!(
            "{indent}if ({guard}) {{\n{indent}    if ({inner}) {{\n{indent}        return {one};\n{indent}    }}\n{indent}}}\n{indent}return {zero};"
        );
        let g = if needs_parens(&guard) { format!("({guard})") } else { guard.clone() };
        let joined = format!(
            "{indent}if ({g} && ({inner})) {{\n{indent}    return {one};\n{indent}}}\n{indent}return {zero};"
        );
        push_unique(&mut out, source, start, end, &nested);
        push_unique(&mut out, source, start, end, &joined);
    }

    // 2. Unbraced `if (cond) return <expr & 1>; return 0;`
    let unbraced = re_m(
        r"^([ \t]*)if\s*\(([^{};\n]+)\)\s*\n?[ \t]*return\s+([^;{}\n]+);\s*\n[ \t]*return\s+(0|FALSE|false)\s*;",
    );
    for m in finditer(&unbraced, source, region_start, region_end) {
        let (Some(start), Some(end)) = (m[0], m[1]) else { continue };
        let indent: String = group(source, &m, 1).iter().collect();
        let guard: String = group(source, &m, 2).iter().collect::<String>().trim().to_string();
        let value: String = group(source, &m, 3).iter().collect();
        let zero: String = group(source, &m, 4).iter().collect();
        let Some(inner) = single_bit_expr(&value) else { continue };
        let one = if zero == "0" { "1" } else if zero == "FALSE" { "TRUE" } else { "true" };

        let nested = format!(
            "{indent}if ({guard}) {{\n{indent}    if ({inner}) {{\n{indent}        return {one};\n{indent}    }}\n{indent}}}\n{indent}return {zero};"
        );
        let g = if needs_parens(&guard) { format!("({guard})") } else { guard.clone() };
        let joined = format!(
            "{indent}if ({g} && ({inner})) {{\n{indent}    return {one};\n{indent}}}\n{indent}return {zero};"
        );
        push_unique(&mut out, source, start, end, &nested);
        push_unique(&mut out, source, start, end, &joined);
    }

    // 3. Braced `if (cond) { <stmts> return <expr & 1>; } return 0;`
    let braced_prefix = re_m(
        r"^([ \t]*)if\s*\(([^{};\n]+)\)\s*\{\n((?:[ \t]*[^;{}\n]+;\s*\n)+?)([ \t]*)return\s+([^;{}\n]+);\s*\n[ \t]*\}\s*\n[ \t]*return\s+(0|FALSE|false)\s*;",
    );
    for m in finditer(&braced_prefix, source, region_start, region_end) {
        let (Some(start), Some(end)) = (m[0], m[1]) else { continue };
        let indent: String = group(source, &m, 1).iter().collect();
        let guard: String = group(source, &m, 2).iter().collect::<String>().trim().to_string();
        let prefix: String = group(source, &m, 3).iter().collect();
        let ret_indent: String = group(source, &m, 4).iter().collect();
        let value: String = group(source, &m, 5).iter().collect();
        let zero: String = group(source, &m, 6).iter().collect();
        let Some(inner) = single_bit_expr(&value) else { continue };
        let one = if zero == "0" { "1" } else if zero == "FALSE" { "TRUE" } else { "true" };

        let nested = format!(
            "{indent}if ({guard}) {{\n{prefix}{ret_indent}if ({inner}) {{\n{ret_indent}    return {one};\n{ret_indent}}}\n{indent}}}\n{indent}return {zero};"
        );
        push_unique(&mut out, source, start, end, &nested);
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_single_bit_return.variants" => {
            let v = variants(&text(a[0]), &text(a.get(1).copied().unwrap_or("")));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IS_PAK_PLUGGED: &str = "s32 isPakPlugged(void) {
    u8 sp10;

    if (osPfsIsPlug(&gPadMesgQueue, &sp10) == 0) {
        return sp10 & 1;
    }
    return 0;
}
";

    fn texts(src: &str, func: &str) -> Vec<String> {
        variants(&cs(src), &cs(func))
            .into_iter()
            .map(|(f, t)| {
                assert_eq!(f, cs(FAMILY));
                t.iter().collect()
            })
            .collect()
    }

    #[test]
    fn rewrites_is_pak_plugged_seed_to_exact_nested_shape() {
        let out = texts(IS_PAK_PLUGGED, "isPakPlugged");
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0],
            "s32 isPakPlugged(void) {
    u8 sp10;

    if (osPfsIsPlug(&gPadMesgQueue, &sp10) == 0) {
        if (sp10 & 1) {
            return 1;
        }
    }
    return 0;
}
"
        );
        assert_eq!(
            out[1],
            "s32 isPakPlugged(void) {
    u8 sp10;

    if (osPfsIsPlug(&gPadMesgQueue, &sp10) == 0 && (sp10 & 1)) {
        return 1;
    }
    return 0;
}
"
        );
    }

    #[test]
    fn handles_parens_casts_shifts_hex_one_and_unbraced_if() {
        let cast_src = "s32 f(u32 x, s32 ok) {
    if (ok) {
        return (s32)((x >> 3) & 0x1U);
    }
    return FALSE;
}
";
        let out = texts(cast_src, "f");
        assert!(out[0].contains("if ((x >> 3) & 0x1U) {\n            return TRUE;\n        }"));

        let unbraced_src = "s32 f(u8 b, s32 ok) {
    if (ok)
        return 1 & b;
    return 0;
}
";
        let out = texts(unbraced_src, "f");
        assert!(out[0].contains("if (ok) {\n        if (1 & b) {\n            return 1;\n        }\n    }\n    return 0;"));
    }

    #[test]
    fn handles_preceding_statements_inside_guard() {
        let src = "s32 f(u8 *p, s32 ok) {
    u8 v;
    if (ok) {
        v = *p;
        return v & 1;
    }
    return 0;
}
";
        let out = texts(src, "f");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("        v = *p;\n        if (v & 1) {\n            return 1;\n        }\n    }\n    return 0;"));
    }

    #[test]
    fn skips_non_single_bit_masks_and_combined_expressions() {
        let mask_two = "s32 f(u8 b, s32 ok) {\n    if (ok) {\n        return b & 2;\n    }\n    return 0;\n}\n";
        assert!(texts(mask_two, "f").is_empty());

        let ored = "s32 f(u8 a, u8 b, s32 ok) {\n    if (ok) {\n        return (a & 1) | b;\n    }\n    return 0;\n}\n";
        assert!(texts(ored, "f").is_empty());

        let nonzero_fallback = "s32 f(u8 b, s32 ok) {\n    if (ok) {\n        return b & 1;\n    }\n    return -1;\n}\n";
        assert!(texts(nonzero_fallback, "f").is_empty());
    }

    #[test]
    fn dispatch_roundtrips_wire_format() {
        use super::super::fmt::wire;
        let out = dispatch(
            "nested_single_bit_return.variants",
            &[&wire(IS_PAK_PLUGGED), &wire("isPakPlugged")],
        )
        .expect("dispatch should match");
        assert!(out.contains("nested_single_bit_return") || out.contains("6e.65.73.74.65.64"));
    }
}
