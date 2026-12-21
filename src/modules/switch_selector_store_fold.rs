//! Rust-only repair: fold an assignment immediately preceding a `switch` into the `switch` selector.
//!
//! ```text
//! s0->f81 = arg3;
//! switch (arg3 & 0xFF) {   ->   switch (s0->f81 = arg3) {
//! ```
//!
//! Under IDO (`-O2 -mips2`), storing a `u8` parameter into a struct field before `switch (arg3 & 0xFF)`
//! causes the compiler to emit two `lbu` loads and schedule `sb` before the range check, whereas writing
//! `switch (s0->f81 = arg3)` keeps a single `lbu`, emits `andi $t1, $t0, 0xff`, and schedules `sb` into
//! the range-check branch delay slot.
//!
//! On `aero-fighters-assaul` `func_80289128` (157 insns, `ido-6.0-tables4 -O2 -mips2`), folding
//! `s0->f81 = arg3;` into `switch (s0->f81 = arg3)` (together with `u8 fCD` and store order) reduced
//! the diff from score 665 to 90 (eliminating the duplicate `lbu`, missing `andi`, and misaligned `sb`).
use super::csource::{blank, find, rfind_char};
use super::pattern_repairs::{close, finditer, re, slice, splice, Edit};
use super::wave3_m_util::strip;
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

type Text = Vec<char>;

const FAMILY: &str = "switch_selector_store_fold";
const LIMIT: usize = 6;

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

fn strip_outer_parens(mut t: &[char]) -> &[char] {
    loop {
        t = strip(t);
        if t.len() < 2 || t[0] != '(' || t[t.len() - 1] != ')' {
            return t;
        }
        let mut depth = 0i64;
        let mut wraps_all = true;
        for (i, &c) in t.iter().enumerate() {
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
            t = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

fn strip_leading_cast<'a>(mut t: &'a [char]) -> &'a [char] {
    let cast_re = re(r"^\(\s*(?:(?:unsigned|signed)\s+)?(?:u8|s8|u16|s16|u32|s32|int|char|short|long)\s*\)\s*");
    loop {
        t = strip_outer_parens(t);
        if let Some(m) = cast_re.match_at(t, 0) {
            t = &t[m[1].unwrap()..];
        } else {
            return t;
        }
    }
}

/// Extract the base identifier from a switch selector such as `arg3`, `(s32)(arg3 & 0xFF)`, or `(u8)arg3`.
fn selector_base_ident(sel: &[char]) -> Option<String> {
    let inner = strip_leading_cast(sel);
    let id_re = re(r"^[A-Za-z_]\w*$");
    if id_re.match_at(inner, 0).is_some() {
        return Some(st(inner));
    }
    let masked_re = re(r"^([A-Za-z_]\w*)\s*&\s*(?:0[xX][fF]{2,4}|255|65535)[uU]?$");
    if let Some(m) = masked_re.match_at(inner, 0) {
        let s = m[2].unwrap();
        let e = m[3].unwrap();
        return Some(st(&inner[s..e]));
    }
    None
}

/// Find a simple assignment statement `LHS = RHS;` immediately preceding `switch_start`.
fn preceding_simple_store(
    source: &[char],
    clean: &[char],
    body_start: usize,
    switch_start: usize,
) -> Option<(usize, String, String)> {
    let ws = |c: char| c == ' ' || c == '\t' || c == '\n' || c == '\r';
    let mut semi = switch_start;
    while semi > body_start && ws(clean[semi - 1]) {
        semi -= 1;
    }
    if semi == body_start || clean[semi - 1] != ';' {
        return None;
    }
    let stmt_end = semi - 1;
    // Walk backwards to the previous statement boundary (`;`, `{`, `}`, or `:`).
    let mut stmt_start = stmt_end;
    let mut paren = 0i64;
    let mut bracket = 0i64;
    while stmt_start > body_start {
        let c = clean[stmt_start - 1];
        match c {
            ')' => paren += 1,
            '(' => {
                if paren == 0 {
                    break;
                }
                paren -= 1;
            }
            ']' => bracket += 1,
            '[' => {
                if bracket == 0 {
                    break;
                }
                bracket -= 1;
            }
            ';' | '{' | '}' | ':' if paren == 0 && bracket == 0 => break,
            _ => {}
        }
        stmt_start -= 1;
    }
    while stmt_start < stmt_end && ws(clean[stmt_start]) {
        stmt_start += 1;
    }
    if stmt_start >= stmt_end {
        return None;
    }
    let stmt_clean = slice(clean, stmt_start, stmt_end);
    let stmt_raw = slice(source, stmt_start, stmt_end);
    // Reject side-effecting operators, multiple statements, or calls.
    if re(r"\+\+|--").search(stmt_clean, 0).is_some() {
        return None;
    }
    // Find the single top-level `=` (not `==`, `!=`, `<=`, `>=`, or compound assignment).
    let mut depth = 0i64;
    let mut eq_pos = None;
    for (i, &c) in stmt_clean.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            '=' if depth == 0 => {
                let prev = if i > 0 { Some(stmt_clean[i - 1]) } else { None };
                let next = stmt_clean.get(i + 1).copied();
                if matches!(
                    prev,
                    Some('=') | Some('!') | Some('<') | Some('>') | Some('+') | Some('-') | Some('*') | Some('/') | Some('%') | Some('&') | Some('|') | Some('^')
                ) || next == Some('=')
                {
                    return None;
                }
                if eq_pos.is_some() {
                    return None;
                }
                eq_pos = Some(i);
            }
            _ => {}
        }
    }
    let eq = eq_pos?;
    let lhs_clean = strip(&stmt_clean[..eq]);
    let rhs_clean = strip(&stmt_clean[eq + 1..]);
    if lhs_clean.is_empty() || rhs_clean.is_empty() {
        return None;
    }
    // LHS must be a field/deref/lvalue (must contain `->`, `.`, `[`, or `*`), not a bare local declaration.
    if !lhs_clean.iter().any(|&c| c == '>' || c == '.' || c == '[' || c == '*') {
        return None;
    }
    // Reject declarations or keywords on LHS.
    let decl_kw = re(r"^(?:u8|s8|u16|s16|u32|s32|u64|s64|f32|f64|int|char|short|long|unsigned|signed|void|const|static|register|volatile|return|if|else|case|default)\b");
    if decl_kw.match_at(lhs_clean, 0).is_some() {
        return None;
    }
    // RHS must be a simple identifier (optionally cast).
    let rhs_inner = strip_leading_cast(rhs_clean);
    if re(r"^[A-Za-z_]\w*$").match_at(rhs_inner, 0).is_none() {
        return None;
    }
    let lhs_raw = st(strip(&stmt_raw[..eq]));
    let rhs_raw = st(strip(&stmt_raw[eq + 1..]));
    // Expand removal to start of the store's line if only whitespace precedes it.
    let line_start = (rfind_char(source, '\n', stmt_start) + 1) as usize;
    let remove_start = if strip(&source[line_start..stmt_start]).is_empty() {
        line_start
    } else {
        stmt_start
    };
    Some((remove_start, lhs_raw, rhs_raw))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else {
        return vec![];
    };
    let clean = blank(source);
    let sw_re = re(r"\bswitch\s*\(");
    let mut edits: Vec<Edit> = vec![];

    for m in finditer(&sw_re, &clean, span.0, span.1) {
        let sw_start = m[0].unwrap();
        let paren_open = m[1].unwrap() - 1;
        let Some(paren_close) = close(&clean, paren_open, '(', ')') else {
            continue;
        };
        let sel_clean = slice(&clean, paren_open + 1, paren_close - 1);
        let Some((remove_start, lhs_raw, rhs_raw)) =
            preceding_simple_store(source, &clean, span.0, sw_start)
        else {
            continue;
        };
        let rhs_ident = st(strip_leading_cast(&cs(&rhs_raw)));
        let sel_matches_rhs = selector_base_ident(sel_clean).is_some_and(|id| id == rhs_ident);
        let sel_matches_lhs = st(strip_leading_cast(sel_clean)) == lhs_raw;
        if !sel_matches_rhs && !sel_matches_lhs {
            continue;
        }
        // Keep the switch's own indentation by removing from `remove_start` up to the switch's line start
        // (or `sw_start` if on the same line), and replacing the selector inside `switch (...)`.
        let sw_line_start = (rfind_char(source, '\n', sw_start) + 1) as usize;
        let ind: String = if strip(&source[sw_line_start..sw_start]).is_empty() {
            source[sw_line_start..sw_start].iter().collect()
        } else {
            String::new()
        };
        let replacement = format!("{ind}switch ({lhs_raw} = {rhs_raw})");
        edits.push((remove_start, paren_close, cs(&replacement)));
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
        "switch_selector_store_fold.variants" => {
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
    fn folds_masked_u8_field_store_into_switch_selector() {
        let src = "\
void func_80289128(Obj *s0, u8 arg3) {
    s0->f81 = arg3;
    switch (arg3 & 0xFF) {
    case 1:
        s0->fCC = 1;
        break;
    }
}
";
        let out = run(src, "func_80289128");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("    switch (s0->f81 = arg3) {\n"), "{}", out[0]);
        assert!(!out[0].contains("s0->f81 = arg3;\n"), "{}", out[0]);
    }

    #[test]
    fn folds_unmasked_or_lhs_selector() {
        let src = "\
void f(Obj *s0, u8 arg3) {
    s0->f81 = arg3;
    switch (s0->f81) {
    case 1:
        break;
    }
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("    switch (s0->f81 = arg3) {\n"), "{}", out[0]);
    }

    #[test]
    fn skips_unrelated_store_or_call_rhs() {
        let src = "\
void f(Obj *s0, u8 arg3, u8 other) {
    s0->f81 = other;
    switch (arg3 & 0xFF) {
    case 1:
        break;
    }
}
";
        assert!(run(src, "f").is_empty());

        let src_call = "\
void f(Obj *s0, u8 arg3) {
    s0->f81 = get_val(arg3);
    switch (arg3) {
    case 1:
        break;
    }
}
";
        assert!(run(src_call, "f").is_empty());
    }
}
