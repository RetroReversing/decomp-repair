//! Rust-only repair: shift a counted `for` loop's integer literal `(start, bound)` pair together by `-1` or `+1`.
//!
//! When a saved candidate or borrowed loop has the right body and frame, but starts at 1 with bound 4 instead of
//! starting at 0 with bound 3 (for example, an inner-dependent loop `for (i = 0; i < 3; i++) for (j = 0; j < i; j++)`
//! where the `i == 0` trip is skipped by `blez` and earlier attempts guessed `for (i = 1; i < 4; i++)`), single-literal
//! rewrites cannot fix both bounds together, and whole-function constant replacement (`target_constant_repairs`) skips
//! `0`/`1` and collides with array dimensions like `f32 m[4][4]`.
//!
//! Each child shifts one counted `for (i = A; i < B; i++)` header (also `<=` and `!=`) in the target function:
//! - if `A >= 1` and `B >= 2`, emit `(A - 1, B - 1)`;
//! - if `A == 0`, emit `(A + 1, B + 1)`.
//!
//! Measured on an N64 rigid-transform matrix inverse (`ido-7.1 -O2 -mips2 -G 0 -non_shared -Xcpluscomm
//! -Wab,-r4300_mul -woff 649,838,712`, 99 instructions): `for (i = 1; i < 4; i++)` -> `for (i = 0; i < 3; i++)`
//! went 350 -> 0 (byte-identical).

use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "for_loop_bound_shift",
    families: &["for_loop_bound_shift"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "for_loop_bound_shift";
const LIMIT: usize = 8;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident_str(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_ident) && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn skip_ws(s: &[char], mut i: usize, end: usize) -> usize {
    while i < end && s[i].is_whitespace() {
        i += 1;
    }
    i
}

fn trim_span(s: &[char], mut start: usize, mut end: usize) -> (usize, usize) {
    while start < end && s[start].is_whitespace() {
        start += 1;
    }
    while end > start && s[end - 1].is_whitespace() {
        end -= 1;
    }
    (start, end)
}

fn closing(s: &[char], open: usize, limit: usize) -> Option<usize> {
    let (left, right) = match s.get(open)? {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0i32;
    for (i, &c) in s.iter().enumerate().take(limit).skip(open) {
        if c == left {
            depth += 1;
        } else if c == right {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

#[derive(Clone, Copy)]
struct IntLit {
    start: usize,
    end: usize,
    value: i64,
    hex: bool,
    upper_hex: bool,
}

fn parse_uint_lit(s: &[char], from: usize, to: usize) -> Option<IntLit> {
    let (a, b) = trim_span(s, from, to);
    if a >= b {
        return None;
    }
    let text: String = s[a..b].iter().collect();
    if let Some(rest) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let value = i64::from_str_radix(rest, 16).ok()?;
        let upper_hex = rest.chars().any(|c| c.is_ascii_uppercase());
        return Some(IntLit { start: a, end: b, value, hex: true, upper_hex });
    }
    if !text.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if text.len() > 1 && text.starts_with('0') {
        return None;
    }
    let value = text.parse::<i64>().ok()?;
    Some(IntLit { start: a, end: b, value, hex: false, upper_hex: false })
}

fn format_lit(lit: IntLit, new_val: i64) -> String {
    if lit.hex && new_val != 0 {
        if lit.upper_hex {
            format!("0x{:X}", new_val)
        } else {
            format!("0x{:x}", new_val)
        }
    } else {
        format!("{}", new_val)
    }
}

fn is_unit_increment(s: &[char], from: usize, to: usize, var: &str) -> bool {
    let tight: String = s[from..to].iter().filter(|c| !c.is_whitespace()).collect();
    tight == format!("{var}++")
        || tight == format!("++{var}")
        || tight == format!("{var}+=1")
        || tight == format!("{var}={var}+1")
        || tight == format!("{var}=1+{var}")
}

struct ForHeaderBounds {
    init_lit: IntLit,
    bound_lit: IntLit,
}

fn parse_for_header(clean: &[char], open_paren: usize, close_paren: usize) -> Option<ForHeaderBounds> {
    let mut semis = Vec::new();
    let mut depth = 0i32;
    for (i, &c) in clean.iter().enumerate().take(close_paren).skip(open_paren + 1) {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ';' if depth == 0 => semis.push(i),
            _ => {}
        }
    }
    if semis.len() != 2 {
        return None;
    }
    let (init_a, init_b) = trim_span(clean, open_paren + 1, semis[0]);
    let (cond_a, cond_b) = trim_span(clean, semis[0] + 1, semis[1]);
    let (step_a, step_b) = trim_span(clean, semis[1] + 1, close_paren);

    // Parse `VAR = START_LIT`
    let eq_pos = (init_a..init_b).find(|&i| clean[i] == '=')?;
    if eq_pos > init_a && matches!(clean[eq_pos - 1], '=' | '!' | '<' | '>' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^') {
        return None;
    }
    if eq_pos + 1 < init_b && clean[eq_pos + 1] == '=' {
        return None;
    }
    let (va, vb) = trim_span(clean, init_a, eq_pos);
    let var: String = clean[va..vb].iter().collect();
    if !is_ident_str(&var) {
        return None;
    }
    let init_lit = parse_uint_lit(clean, eq_pos + 1, init_b)?;

    // Parse `VAR (< | <= | !=) END_LIT`
    let var_chars: Vec<char> = var.chars().collect();
    if cond_b < cond_a + var_chars.len() || clean[cond_a..cond_a + var_chars.len()] != var_chars[..] {
        return None;
    }
    let after_var = cond_a + var_chars.len();
    if after_var < cond_b && is_ident(clean[after_var]) {
        return None;
    }
    let op_start = skip_ws(clean, after_var, cond_b);
    let op_end = if op_start + 1 < cond_b && ((clean[op_start] == '<' && clean[op_start + 1] == '=') || (clean[op_start] == '!' && clean[op_start + 1] == '=')) {
        op_start + 2
    } else if op_start < cond_b && clean[op_start] == '<' {
        op_start + 1
    } else {
        return None;
    };
    let bound_lit = parse_uint_lit(clean, op_end, cond_b)?;
    if bound_lit.value <= init_lit.value {
        return None;
    }

    // Parse unit increment step on the same counter
    if !is_unit_increment(clean, step_a, step_b, &var) {
        return None;
    }

    Some(ForHeaderBounds { init_lit, bound_lit })
}

fn replace_two(source: &[char], a: (usize, usize, String), b: (usize, usize, String)) -> Vec<char> {
    // a.start < a.end <= b.start < b.end
    let mut out = Vec::with_capacity(source.len() + 8);
    out.extend_from_slice(&source[..a.0]);
    out.extend(a.2.chars());
    out.extend_from_slice(&source[a.1..b.0]);
    out.extend(b.2.chars());
    out.extend_from_slice(&source[b.1..]);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(sp) = find(source, name) else { return Vec::new() };
    let clean = blank(source);
    let opening = (sp.0..sp.1).find(|&i| clean[i] == '{');
    let Some(opening) = opening else { return Vec::new() };
    let Some(end) = closing(&clean, opening, clean.len()) else { return Vec::new() };

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let kw: [char; 3] = ['f', 'o', 'r'];
    let mut i = opening;
    while i + 3 < end && out.len() < LIMIT {
        if clean[i..i + 3] == kw && (i == opening || !is_ident(clean[i - 1])) && !is_ident(clean[i + 3]) {
            let p = skip_ws(&clean, i + 3, end);
            if p < end && clean[p] == '(' {
                if let Some(cp) = closing(&clean, p, end) {
                    if let Some(hdr) = parse_for_header(&clean, p, cp) {
                        if hdr.init_lit.value >= 1 && hdr.bound_lit.value >= 2 && out.len() < LIMIT {
                            let s0 = format_lit(hdr.init_lit, hdr.init_lit.value - 1);
                            let s1 = format_lit(hdr.bound_lit, hdr.bound_lit.value - 1);
                            let cand = replace_two(
                                source,
                                (hdr.init_lit.start, hdr.init_lit.end, s0),
                                (hdr.bound_lit.start, hdr.bound_lit.end, s1),
                            );
                            if !out.iter().any(|(_, t)| *t == cand) {
                                out.push((cs(FAMILY), cand));
                            }
                        }
                        if hdr.init_lit.value == 0 && hdr.bound_lit.value < i64::MAX && out.len() < LIMIT {
                            let s0 = format_lit(hdr.init_lit, hdr.init_lit.value + 1);
                            let s1 = format_lit(hdr.bound_lit, hdr.bound_lit.value + 1);
                            let cand = replace_two(
                                source,
                                (hdr.init_lit.start, hdr.init_lit.end, s0),
                                (hdr.bound_lit.start, hdr.bound_lit.end, s1),
                            );
                            if !out.iter().any(|(_, t)| *t == cand) {
                                out.push((cs(FAMILY), cand));
                            }
                        }
                    }
                    i = cp + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "for_loop_bound_shift.variants" => {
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
        let s: Vec<char> = src.chars().collect();
        variants(&s, &cs(name)).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn shifts_one_based_transpose_loop_to_zero_based() {
        let src = "\
void func_8022A2F0(void *arg0, f32 (*arg1)[4]) {
    f32 sp50[4][4];
    s32 i;
    s32 j;

    copy_matrix(sp50, arg1);
    for (i = 1; i < 4; i++) {
        for (j = 0; j < i; j++) {
            sp50[i][j] = arg1[j][i];
            sp50[j][i] = arg1[i][j];
        }
    }
    copy_matrix(arg0, sp50);
}
";
        let out = run(src, "func_8022A2F0");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("for (i = 0; i < 3; i++)"));
        assert!(out[0].contains("f32 sp50[4][4];"));
    }

    #[test]
    fn shifts_zero_based_loop_up_and_preserves_hex() {
        let src = "void f(s32 *a) {\n    s32 i;\n    for (i = 0; i < 0x10; i++) {\n        a[i] = 0;\n    }\n}\n";
        let out = run(src, "f");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("for (i = 1; i < 0x11; i++)"));
    }

    #[test]
    fn skips_non_constant_bounds_and_other_functions() {
        let src = "\
void other(void) {
    s32 i;
    for (i = 1; i < 4; i++) {}
}
void f(s32 n) {
    s32 i;
    for (i = 0; i < n; i++) {}
}
";
        assert!(run(src, "f").is_empty());
    }
}
