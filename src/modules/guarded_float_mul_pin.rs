//! Rust-only repair: pin a constant float multiplication (`C1 * C2`, or an
//! assignment-pinned form `(a = C1) * (b = C2)` / `C1 * (b = C2)`) through a
//! `if (1) { __repair_fmul_0 = C1; }` guard at the start of the function body.
//!
//! Under IDO 7.1 (`-O2 -mips2`), a plain constant float product like `1.0f * 255.0f`
//! (from a macro or inlined constant) is constant-folded to `255.0f`, dropping both
//! `lui`/`mtc1` loads and the `mul.s`. Pinning via assignment expressions
//! `(__repair_pin_0 = 1.0f) * (__repair_pin_1 = 255.0f)` or `1.0f * (b = 255.0f)`
//! prevents folding, but IDO evaluates the assigned operand first and swaps the
//! two `lui`/`mtc1` constant loads (score 20 on `aero-fighters-assaul/func_8031CE0C`).
//! Initializing a local inside `if (1) { __repair_fmul_0 = C1; }` at the top of the
//! function body and multiplying `(__repair_fmul_0 * C2)` prevents constant folding
//! while preserving `C1`-then-`C2` load order and keeping earlier float constants
//! hoisted to the top (20 -> 0 on `func_8031CE0C`).

use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guarded_float_mul_pin",
    families: &["guarded_float_mul_pin"],
    needs: &["source", "name"],
    order: 168,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guarded_float_mul_pin";
const TEMP_NAME: &str = "__repair_fmul_0";

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip_ws(t: &[char], mut i: usize, end: usize) -> usize {
    while i < end && t[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn rskip_ws(t: &[char], start: usize, mut i: usize) -> usize {
    while i > start && t[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    i
}

fn matching_close(t: &[char], open: usize, end: usize) -> Option<usize> {
    if open >= end || t[open] != '(' {
        return None;
    }
    let mut depth = 0i32;
    for i in open..end {
        match t[i] {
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

fn matching_open(t: &[char], start: usize, close: usize) -> Option<usize> {
    if close < start || t[close] != ')' {
        return None;
    }
    let mut depth = 0i32;
    let mut i = close;
    loop {
        match t[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        if i == start {
            break;
        }
        i -= 1;
    }
    None
}

fn slice_str(t: &[char], lo: usize, hi: usize) -> String {
    t[lo..hi].iter().collect()
}

fn is_keyword(s: &str) -> bool {
    matches!(
        s,
        "if" | "else"
            | "while"
            | "for"
            | "switch"
            | "return"
            | "do"
            | "sizeof"
            | "case"
            | "goto"
            | "break"
            | "continue"
            | "default"
    )
}

fn contains_ident(t: &[char], lo: usize, hi: usize, ident: &str) -> bool {
    let ic: Vec<char> = ident.chars().collect();
    if ic.is_empty() || hi <= lo || hi - lo < ic.len() {
        return false;
    }
    for i in lo..=hi - ic.len() {
        if t[i..i + ic.len()] == ic[..] {
            let left_ok = i == lo || !is_ident_char(t[i - 1]);
            let right_ok = i + ic.len() == hi || !is_ident_char(t[i + ic.len()]);
            if left_ok && right_ok {
                return true;
            }
        }
    }
    false
}

/// Check whether `s` is a plain C float literal like `1.0f`, `255.0f`, `0.5`, `-1.0f`, `.5f`.
fn is_float_literal(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() {
        return false;
    }
    let s = s.strip_prefix('-').or_else(|| s.strip_prefix('+')).unwrap_or(s);
    let s = s.trim();
    if s.is_empty() {
        return false;
    }
    let has_f_suffix = s.ends_with('f') || s.ends_with('F');
    let core = if has_f_suffix { &s[..s.len() - 1] } else { s };
    if core.is_empty() {
        return false;
    }
    let mut has_dot = false;
    let mut has_exp = false;
    let mut has_digit = false;
    let bytes = core.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit() {
            has_digit = true;
        } else if b == b'.' && !has_dot && !has_exp {
            has_dot = true;
        } else if (b == b'e' || b == b'E') && has_digit && !has_exp {
            has_exp = true;
            if i + 1 < bytes.len() && (bytes[i + 1] == b'+' || bytes[i + 1] == b'-') {
                i += 1;
            }
            if i + 1 >= bytes.len() || !bytes[i + 1].is_ascii_digit() {
                return false;
            }
        } else {
            return false;
        }
        i += 1;
    }
    has_digit && (has_dot || has_exp)
}

/// Parse an operand that is either a float literal (`1.0f`) or a parenthesized assignment
/// to a local variable (`(var = 1.0f)`), returning the float literal text.
fn extract_float_operand(s: &str) -> Option<String> {
    let mut cur = s.trim();
    loop {
        if is_float_literal(cur) {
            return Some(cur.to_string());
        }
        if cur.starts_with('(') && cur.ends_with(')') {
            let chars: Vec<char> = cur.chars().collect();
            if matching_close(&chars, 0, chars.len()) == Some(chars.len() - 1) {
                cur = cur[1..cur.len() - 1].trim();
                continue;
            }
        }
        // Check `ident = float_literal`
        if let Some(eq_pos) = cur.find('=') {
            let lhs = cur[..eq_pos].trim();
            let rhs = cur[eq_pos + 1..].trim();
            if !rhs.starts_with('=')
                && !lhs.is_empty()
                && is_ident_start(lhs.chars().next().unwrap())
                && lhs.chars().all(is_ident_char)
                && !is_keyword(lhs)
                && is_float_literal(rhs)
            {
                return Some(rhs.to_string());
            }
        }
        return None;
    }
}

/// Scan left from `mul_pos` to find the start of the left operand (either a parenthesized
/// group `(...)` or a float literal token).
fn scan_left_operand(clean: &[char], body_start: usize, mul_pos: usize) -> Option<usize> {
    let end = rskip_ws(clean, body_start, mul_pos);
    if end <= body_start {
        return None;
    }
    if clean[end - 1] == ')' {
        matching_open(clean, body_start, end - 1)
    } else {
        let mut i = end;
        while i > body_start {
            let c = clean[i - 1];
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' {
                i -= 1;
            } else {
                break;
            }
        }
        if i < end {
            Some(i)
        } else {
            None
        }
    }
}

/// Scan right from `mul_pos + 1` to find the end of the right operand (either a parenthesized
/// group `(...)` or a float literal token).
fn scan_right_operand(clean: &[char], mul_pos: usize, body_end: usize) -> Option<usize> {
    let start = skip_ws(clean, mul_pos + 1, body_end);
    if start >= body_end {
        return None;
    }
    if clean[start] == '(' {
        matching_close(clean, start, body_end).map(|c| c + 1)
    } else {
        let mut i = start;
        if i < body_end && (clean[i] == '+' || clean[i] == '-') {
            i += 1;
        }
        while i < body_end {
            let c = clean[i];
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' {
                i += 1;
            } else {
                break;
            }
        }
        if i > start {
            Some(i)
        } else {
            None
        }
    }
}

struct Stmt {
    line_start: usize,
    start: usize,
    semi: usize,
}

fn collect_top_stmts(clean: &[char], body_start: usize, body_end: usize) -> Vec<Stmt> {
    let mut out = Vec::new();
    let mut brace = 0i32;
    let mut paren = 0i32;
    let mut region = body_start;
    let mut i = body_start;
    while i < body_end {
        match clean[i] {
            '{' => {
                brace += 1;
                region = i + 1;
            }
            '}' => {
                brace -= 1;
                region = i + 1;
            }
            '(' => paren += 1,
            ')' => paren -= 1,
            ';' if brace == 0 && paren == 0 => {
                let start = skip_ws(clean, region, i);
                if start < i {
                    let mut line_start = start;
                    while line_start > body_start && clean[line_start - 1] != '\n' {
                        line_start -= 1;
                    }
                    out.push(Stmt {
                        line_start,
                        start,
                        semi: i,
                    });
                }
                region = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn is_local_decl_stmt(clean: &[char], st: &Stmt) -> bool {
    let s = slice_str(clean, st.start, st.semi);
    if s.contains('(') {
        return false;
    }
    // Allow initialized or uninitialized scalar/array declarations like `f32 a = 1.0f;` or `s32 x;`.
    let head = s.split('=').next().unwrap_or("").trim();
    let parts: Vec<&str> = head.split_whitespace().collect();
    if parts.len() < 2 {
        return false;
    }
    let first = parts[0];
    if is_keyword(first) {
        return false;
    }
    // Reject dereference/pointer-store statements like `*p = 1;`
    if first.starts_with('*') || first.starts_with('(') {
        return false;
    }
    true
}

fn decl_insert_pos(clean: &[char], stmts: &[Stmt], body_start: usize) -> usize {
    let mut last_decl_end = body_start;
    for st in stmts {
        if is_local_decl_stmt(clean, st) {
            last_decl_end = st.semi + 1;
        } else {
            break;
        }
    }
    last_decl_end
}

fn stmt_indent(source: &[char], st: &Stmt) -> String {
    let mut out = String::new();
    for &c in &source[st.line_start..st.start] {
        if c == ' ' || c == '\t' {
            out.push(c);
        } else {
            out.clear();
        }
    }
    out
}

struct FloatMulSite {
    lo: usize,
    hi: usize,
    lhs_lit: String,
    rhs_lit: String,
}

fn find_float_mul_sites(clean: &[char], body_start: usize, body_end: usize) -> Vec<FloatMulSite> {
    let mut sites = Vec::new();
    for i in body_start..body_end {
        if clean[i] != '*' {
            continue;
        }
        // Skip `*=`
        if i + 1 < body_end && clean[i + 1] == '=' {
            continue;
        }
        let Some(lhs_lo) = scan_left_operand(clean, body_start, i) else {
            continue;
        };
        let Some(rhs_hi) = scan_right_operand(clean, i, body_end) else {
            continue;
        };
        // Reject if immediately followed by `*` or `/` (part of a longer product).
        let after_rhs = skip_ws(clean, rhs_hi, body_end);
        if after_rhs < body_end && matches!(clean[after_rhs], '*' | '/') {
            continue;
        }
        // Reject if immediately preceded by `*` or `/`.
        let before_lhs = rskip_ws(clean, body_start, lhs_lo);
        if before_lhs > body_start && matches!(clean[before_lhs - 1], '*' | '/') {
            continue;
        }
        let lhs_str = slice_str(clean, lhs_lo, rskip_ws(clean, lhs_lo, i));
        let rhs_str = slice_str(clean, skip_ws(clean, i + 1, rhs_hi), rhs_hi);
        let Some(lhs_lit) = extract_float_operand(&lhs_str) else {
            continue;
        };
        let Some(rhs_lit) = extract_float_operand(&rhs_str) else {
            continue;
        };

        // Expand to swallow an enclosing `(0, <mul>)` comma wrapper if present.
        let mut span_lo = lhs_lo;
        let mut span_hi = rhs_hi;
        let b = rskip_ws(clean, body_start, span_lo);
        let a = skip_ws(clean, span_hi, body_end);
        if b > body_start && a < body_end && clean[b - 1] == ',' && clean[a] == ')' {
            if let Some(open) = matching_open(clean, body_start, a) {
                let prefix = slice_str(clean, open + 1, b - 1);
                if prefix.trim() == "0" {
                    span_lo = open;
                    span_hi = a + 1;
                }
            }
        }

        sites.push(FloatMulSite {
            lo: span_lo,
            hi: span_hi,
            lhs_lit,
            rhs_lit,
        });
        if sites.len() >= 3 {
            break;
        }
    }
    sites
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(v) = view(source, name) else {
        return vec![];
    };
    let body_start = v.opening + 1;
    let body_end = v.end.saturating_sub(1);
    if body_start >= body_end {
        return vec![];
    }
    if contains_ident(&v.clean, body_start, body_end, TEMP_NAME) {
        return vec![];
    }

    let sites = find_float_mul_sites(&v.clean, body_start, body_end);
    if sites.is_empty() {
        return vec![];
    }

    let stmts = collect_top_stmts(&v.clean, body_start, body_end);
    let indent = stmts
        .first()
        .map(|s| stmt_indent(source, s))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "    ".to_string());
    let insert_pos = decl_insert_pos(&v.clean, &stmts, body_start);

    let mut out = Vec::new();
    for site in &sites {
        // Variant 1: guard LHS literal (`if (1) { __repair_fmul_0 = C1; }`) -> `(__repair_fmul_0 * C2)`.
        let decl_and_guard_1 = format!(
            "\n{}f32 {};\n{}if (1) {{ {} = {}; }}",
            indent, TEMP_NAME, indent, TEMP_NAME, site.lhs_lit
        );
        let repl_1 = format!("({} * {})", TEMP_NAME, site.rhs_lit);
        let cand1 = edit(
            source,
            &[
                (insert_pos, insert_pos, cs(&decl_and_guard_1)),
                (site.lo, site.hi, cs(&repl_1)),
            ],
        );
        if cand1 != source {
            out.push((cs(FAMILY), cand1));
        }

        // Variant 2: guard RHS literal when distinct (`if (1) { __repair_fmul_0 = C2; }`) -> `(__repair_fmul_0 * C1)`.
        if site.lhs_lit != site.rhs_lit {
            let decl_and_guard_2 = format!(
                "\n{}f32 {};\n{}if (1) {{ {} = {}; }}",
                indent, TEMP_NAME, indent, TEMP_NAME, site.rhs_lit
            );
            let repl_2 = format!("({} * {})", TEMP_NAME, site.lhs_lit);
            let cand2 = edit(
                source,
                &[
                    (insert_pos, insert_pos, cs(&decl_and_guard_2)),
                    (site.lo, site.hi, cs(&repl_2)),
                ],
            );
            if cand2 != source {
                out.push((cs(FAMILY), cand2));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_float_mul_pin.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    #[test]
    fn pins_plain_float_literal_product() {
        let src = cs(
            "void f(void *arg0) {\n\
                 s32 temp_ft5;\n\
                 temp_ft5 = (s32) (1.0f * 255.0f);\n\
                 *((s16 *)arg0) = (s16) temp_ft5;\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 2);
        assert_eq!(s(&res[0].0), FAMILY);
        let v1 = s(&res[0].1);
        assert!(v1.contains("f32 __repair_fmul_0;"));
        assert!(v1.contains("if (1) { __repair_fmul_0 = 1.0f; }"));
        assert!(v1.contains("(__repair_fmul_0 * 255.0f)"));

        let v2 = s(&res[1].1);
        assert!(v2.contains("if (1) { __repair_fmul_0 = 255.0f; }"));
        assert!(v2.contains("(__repair_fmul_0 * 1.0f)"));
    }

    #[test]
    fn rewrites_assignment_pinned_float_product() {
        let src = cs(
            "void f(void *arg0) {\n\
                 f32 b;\n\
                 s32 temp_ft5;\n\
                 temp_ft5 = (s32)(1.0f * (b = 255.0f));\n\
                 *((s16 *)arg0) = (s16) temp_ft5;\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 2);
        let v1 = s(&res[0].1);
        assert!(v1.contains("if (1) { __repair_fmul_0 = 1.0f; }"));
        assert!(v1.contains("temp_ft5 = (s32)((__repair_fmul_0 * 255.0f));"));
    }

    #[test]
    fn rewrites_comma_wrapped_repair_pin_product() {
        let src = cs(
            "void f(void *arg0) {\n\
                 f32 __repair_pin_0 = 1.0f;\n\
                 f32 __repair_pin_1 = 255.0f;\n\
                 s32 temp_ft5;\n\
                 temp_ft5 = (s32)((0, (__repair_pin_0 = 1.0f) * (__repair_pin_1 = 255.0f)));\n\
                 *((s16 *)arg0) = (s16) temp_ft5;\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 2);
        let v1 = s(&res[0].1);
        assert!(v1.contains("if (1) { __repair_fmul_0 = 1.0f; }"));
        assert!(v1.contains("temp_ft5 = (s32)((__repair_fmul_0 * 255.0f));"));
    }

    #[test]
    fn ignores_non_constant_float_products_and_pointer_casts() {
        let src = cs(
            "void f(void *arg0, f32 x) {\n\
                 *((f32 *)arg0) = x * 255.0f;\n\
             }\n",
        );
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
