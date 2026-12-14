//! Rust-only repair: stage masked float-to-int call arguments (`(s32)(float_expr) & 0xFF` / `0xFFFF`)
//! through a shared `s32` local with `void` callee prototypes and a narrow (`u8`/`u16`) parameter prototype.
//!
//! Under IDO 7.1 (`-O2 -mips2`), passing `(s32)(expr) & 0xFF` directly to an unprototyped callee emits
//! `mfc1 $a3, $fN; jal callee; andi $a3, $a3, 0xff`, whereas assigning the float expression to an `s32`
//! local and passing it to a `u8`-prototyped parameter (with preceding discarded-result callees declared
//! `void` so `$v0` is free) emits `mfc1 $v0, $fN; jal callee; andi $a3, $v0, 0xff`. When a single-use
//! float temporary (`temp_fv0 = field;`) feeds a squared expression (`temp_fv0 * temp_fv0 * 255.0f`),
//! inlining that temporary into the `s32` assignment also frees `$v0` on the second call.
//!
//! Because each edit alone leaves the score unchanged (20 -> 20), this module emits the combined rewrite
//! as one child (`float_mask_arg_s32_local`) and, when a preceding float temporary feeds the expression,
//! a second child that also inlines that temporary (`float_mask_arg_s32_local_inline`).

use super::integer_repair_support::{edit, split_args, view};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_mask_arg_s32_local",
    families: &[
        "float_mask_arg_s32_local",
        "float_mask_arg_s32_local_inline",
    ],
    needs: &["source", "name"],
    order: 166,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_mask_arg_s32_local";
const FAMILY_INLINE: &str = "float_mask_arg_s32_local_inline";
const TEMP_NAME: &str = "__repair_farg";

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

fn strip_parens(t: &[char], mut lo: usize, mut hi: usize) -> (usize, usize) {
    loop {
        lo = skip_ws(t, lo, hi);
        hi = rskip_ws(t, lo, hi);
        if hi >= lo + 2 && t[lo] == '(' && t[hi - 1] == ')' {
            if matching_close(t, lo, hi) == Some(hi - 1) {
                lo += 1;
                hi -= 1;
                continue;
            }
        }
        return (lo, hi);
    }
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
    )
}

#[derive(Clone, Debug)]
struct Stmt {
    /// Start of the statement's indentation (just after previous `\n` or `{` or `;`).
    line_start: usize,
    /// First non-whitespace char of the statement.
    start: usize,
    /// Index of the terminating `;`.
    semi: usize,
}

/// Collect simple `;`-terminated statements at brace depth 0 inside `clean[body_start..body_end]`.
fn collect_top_stmts(clean: &[char], body_start: usize, body_end: usize) -> Vec<Stmt> {
    let mut out = Vec::new();
    let mut brace = 0i32;
    let mut paren = 0i32;
    let mut stmt_region_start = body_start;
    let mut i = body_start;
    while i < body_end {
        match clean[i] {
            '{' => {
                brace += 1;
                stmt_region_start = i + 1;
            }
            '}' => {
                brace -= 1;
                stmt_region_start = i + 1;
            }
            '(' => paren += 1,
            ')' => paren -= 1,
            ';' if brace == 0 && paren == 0 => {
                let start = skip_ws(clean, stmt_region_start, i);
                if start < i {
                    // Find start of the line containing `start`.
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
                stmt_region_start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

#[derive(Clone, Debug)]
struct FloatLocal {
    name: String,
    stmt_idx: usize,
}

/// Find simple scalar float local declarations like `f32 temp_fv0;`.
fn find_float_locals(clean: &[char], stmts: &[Stmt]) -> Vec<FloatLocal> {
    let mut out = Vec::new();
    for (idx, st) in stmts.iter().enumerate() {
        let s = slice_str(clean, st.start, st.semi);
        let parts: Vec<&str> = s.split_whitespace().collect();
        if parts.len() == 2
            && matches!(parts[0], "f32" | "f64" | "float" | "double")
            && !parts[1].is_empty()
            && is_ident_start(parts[1].chars().next().unwrap())
            && parts[1].chars().all(is_ident_char)
        {
            out.push(FloatLocal {
                name: parts[1].to_string(),
                stmt_idx: idx,
            });
        }
    }
    out
}

/// Parse a masked int-cast argument `(s32)(<inner>) & 0xFF` or `& 0xFFFF`.
/// Returns `(inner_lo, inner_hi, mask_type, mask_text)` in `clean` coordinates.
fn parse_masked_float_arg(
    clean: &[char],
    arg_lo: usize,
    arg_hi: usize,
    float_locals: &BTreeSet<String>,
) -> Option<(usize, usize, &'static str, String)> {
    let (lo, hi) = strip_parens(clean, arg_lo, arg_hi);
    // Find top-level `&` (not `&&`).
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut amp = None;
    let mut i = lo;
    while i < hi {
        match clean[i] {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            '&' if paren == 0 && bracket == 0 => {
                let prev = i > lo && clean[i - 1] == '&';
                let next = i + 1 < hi && clean[i + 1] == '&';
                if !prev && !next {
                    amp = Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    let amp = amp?;
    let rhs_lo = skip_ws(clean, amp + 1, hi);
    let rhs_hi = rskip_ws(clean, rhs_lo, hi);
    let rhs = slice_str(clean, rhs_lo, rhs_hi);
    let mask_type = match rhs.to_ascii_lowercase().as_str() {
        "0xff" | "255" | "0xffu" | "255u" => "u8",
        "0xffff" | "65535" | "0xffffu" | "65535u" => "u16",
        _ => return None,
    };

    let (lhs_lo, lhs_hi) = strip_parens(clean, lo, amp);
    if lhs_lo >= lhs_hi || clean[lhs_lo] != '(' {
        return None;
    }
    let cast_close = matching_close(clean, lhs_lo, lhs_hi)?;
    let cast_ty: String = clean[lhs_lo + 1..cast_close]
        .iter()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    if !matches!(cast_ty.as_str(), "s32" | "int" | "signedint") {
        return None;
    }
    let (inner_lo, inner_hi) = strip_parens(clean, cast_close + 1, lhs_hi);
    if inner_lo >= inner_hi {
        return None;
    }
    let inner_str = slice_str(clean, inner_lo, inner_hi);
    let has_float = inner_str.contains("f32")
        || inner_str.contains("f64")
        || has_float_literal(&inner_str)
        || float_locals.iter().any(|fl| contains_ident(&inner_str, fl));
    if !has_float {
        return None;
    }
    Some((inner_lo, inner_hi, mask_type, rhs))
}

fn has_float_literal(s: &str) -> bool {
    let b = s.as_bytes();
    for i in 0..b.len() {
        if b[i] == b'.' {
            let prev_digit = i > 0 && b[i - 1].is_ascii_digit();
            let next_digit = i + 1 < b.len() && b[i + 1].is_ascii_digit();
            if prev_digit || next_digit {
                return true;
            }
        }
    }
    false
}

fn contains_ident(s: &str, ident: &str) -> bool {
    let chars: Vec<char> = s.chars().collect();
    let ic: Vec<char> = ident.chars().collect();
    if ic.is_empty() || chars.len() < ic.len() {
        return false;
    }
    for i in 0..=chars.len() - ic.len() {
        if chars[i..i + ic.len()] == ic[..] {
            let left_ok = i == 0 || !is_ident_char(chars[i - 1]);
            let right_ok = i + ic.len() == chars.len() || !is_ident_char(chars[i + ic.len()]);
            if left_ok && right_ok {
                return true;
            }
        }
    }
    false
}

fn count_ident_occurrences(t: &[char], lo: usize, hi: usize, ident: &str) -> usize {
    let ic: Vec<char> = ident.chars().collect();
    if ic.is_empty() || hi <= lo || hi - lo < ic.len() {
        return 0;
    }
    let mut count = 0;
    let mut i = lo;
    while i + ic.len() <= hi {
        if t[i..i + ic.len()] == ic[..] {
            let left_ok = i == lo || !is_ident_char(t[i - 1]);
            let right_ok = i + ic.len() == hi || !is_ident_char(t[i + ic.len()]);
            if left_ok && right_ok {
                count += 1;
                i += ic.len();
                continue;
            }
        }
        i += 1;
    }
    count
}

fn replace_ident(s: &str, ident: &str, replacement: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let ic: Vec<char> = ident.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if i + ic.len() <= chars.len() && chars[i..i + ic.len()] == ic[..] {
            let left_ok = i == 0 || !is_ident_char(chars[i - 1]);
            let right_ok = i + ic.len() == chars.len() || !is_ident_char(chars[i + ic.len()]);
            if left_ok && right_ok {
                out.push_str(replacement);
                i += ic.len();
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

#[derive(Clone, Debug)]
struct CallSite {
    stmt_idx: usize,
    callee: String,
    arg_count: usize,
    arg_idx: usize,
    arg_lo: usize,
    arg_hi: usize,
    inner_lo: usize,
    inner_hi: usize,
    mask_type: &'static str,
    mask_text: String,
}

/// Parse a standalone call statement `callee(args);` and check if one of its args is a masked float cast.
fn parse_call_site(
    clean: &[char],
    stmt_idx: usize,
    st: &Stmt,
    float_locals: &BTreeSet<String>,
) -> Option<CallSite> {
    let mut i = st.start;
    if i >= st.semi || !is_ident_start(clean[i]) {
        return None;
    }
    while i < st.semi && is_ident_char(clean[i]) {
        i += 1;
    }
    let callee = slice_str(clean, st.start, i);
    if is_keyword(&callee) {
        return None;
    }
    let open = skip_ws(clean, i, st.semi);
    if open >= st.semi || clean[open] != '(' {
        return None;
    }
    let close = matching_close(clean, open, st.semi)?;
    if skip_ws(clean, close + 1, st.semi) != st.semi {
        return None;
    }
    let arg_spans = split_args(&clean[open + 1..close]);
    let arg_count = arg_spans.len();
    for (idx, (alo, ahi)) in arg_spans.into_iter().enumerate() {
        let raw_lo = open + 1 + alo;
        let raw_hi = open + 1 + ahi;
        let abs_lo = skip_ws(clean, raw_lo, raw_hi);
        let abs_hi = rskip_ws(clean, abs_lo, raw_hi);
        if let Some((inner_lo, inner_hi, mask_type, mask_text)) =
            parse_masked_float_arg(clean, abs_lo, abs_hi, float_locals)
        {
            return Some(CallSite {
                stmt_idx,
                callee,
                arg_count,
                arg_idx: idx,
                arg_lo: abs_lo,
                arg_hi: abs_hi,
                inner_lo,
                inner_hi,
                mask_type,
                mask_text,
            });
        }
    }
    None
}

#[derive(Clone, Debug)]
struct CalleeDecl {
    name: String,
    start: usize,
    end: usize,
    ret_type: String,
    params_raw: String,
}

/// Find candidate-local function declarations like `s32 foo();` or `s32 foo(s32, s32 *);` before `limit`.
fn find_callee_decls(clean: &[char], limit: usize) -> Vec<CalleeDecl> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < limit {
        // Scan line by line.
        let line_start = i;
        while i < limit && clean[i] != '\n' {
            i += 1;
        }
        let line_end = i;
        if i < limit {
            i += 1;
        }
        let s_lo = skip_ws(clean, line_start, line_end);
        let s_hi = rskip_ws(clean, s_lo, line_end);
        if s_lo >= s_hi || clean[s_hi - 1] != ';' {
            continue;
        }
        let line = slice_str(clean, s_lo, s_hi);
        let Some(lp) = line.find('(') else {
            continue;
        };
        let rest = line[lp..].trim();
        if !rest.ends_with(");") {
            continue;
        }
        let rest_chars: Vec<char> = rest.chars().collect();
        let close = match matching_close(&rest_chars, 0, rest_chars.len()) {
            Some(c) if c + 2 == rest_chars.len() => c,
            _ => continue,
        };
        let params_raw: String = rest_chars[1..close].iter().collect();
        let before = line[..lp].trim();
        let parts: Vec<&str> = before.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let name = *parts.last().unwrap();
        if !is_ident_start(name.chars().next().unwrap_or(' '))
            || !name.chars().all(is_ident_char)
        {
            continue;
        }
        let ret_type = parts[..parts.len() - 1].join(" ");
        if !matches!(
            ret_type.as_str(),
            "s32" | "int" | "u32" | "void" | "extern s32" | "extern int" | "extern void"
        ) {
            continue;
        }
        out.push(CalleeDecl {
            name: name.to_string(),
            start: s_lo,
            end: s_hi,
            ret_type,
            params_raw,
        });
    }
    out
}

/// Return true if every call to `callee` in `clean[body_start..body_end]` is a standalone
/// expression statement (its return value is discarded).
fn is_discarded_callee(clean: &[char], body_start: usize, body_end: usize, callee: &str) -> bool {
    let ic: Vec<char> = callee.chars().collect();
    if ic.is_empty() || body_end <= body_start || body_end - body_start < ic.len() {
        return false;
    }
    let mut found_any = false;
    let mut i = body_start;
    while i + ic.len() <= body_end {
        if clean[i..i + ic.len()] == ic[..] {
            let left_ok = i == body_start || !is_ident_char(clean[i - 1]);
            let right_ok = i + ic.len() == body_end || !is_ident_char(clean[i + ic.len()]);
            if left_ok && right_ok {
                let after = skip_ws(clean, i + ic.len(), body_end);
                if after < body_end && clean[after] == '(' {
                    found_any = true;
                    // Must be preceded (ignoring whitespace) by `{`, `;`, or `}`.
                    let prev = rskip_ws(clean, body_start, i);
                    let prev_ok = prev == body_start
                        || matches!(clean[prev - 1], '{' | ';' | '}');
                    if !prev_ok {
                        return false;
                    }
                    // And its closing `)` must be followed immediately by `;`.
                    let Some(close) = matching_close(clean, after, body_end) else {
                        return false;
                    };
                    let semi = skip_ws(clean, close + 1, body_end);
                    if semi >= body_end || clean[semi] != ';' {
                        return false;
                    }
                }
                i += ic.len();
                continue;
            }
        }
        i += 1;
    }
    found_any
}

/// Check if all calls to `callee` in the body have the exact same argument count `expected`.
fn all_calls_have_arity(
    clean: &[char],
    body_start: usize,
    body_end: usize,
    callee: &str,
    expected: usize,
) -> bool {
    let ic: Vec<char> = callee.chars().collect();
    if ic.is_empty() || body_end <= body_start || body_end - body_start < ic.len() {
        return false;
    }
    let mut i = body_start;
    while i + ic.len() <= body_end {
        if clean[i..i + ic.len()] == ic[..] {
            let left_ok = i == body_start || !is_ident_char(clean[i - 1]);
            let right_ok = i + ic.len() == body_end || !is_ident_char(clean[i + ic.len()]);
            if left_ok && right_ok {
                let after = skip_ws(clean, i + ic.len(), body_end);
                if after < body_end && clean[after] == '(' {
                    let Some(close) = matching_close(clean, after, body_end) else {
                        return false;
                    };
                    let args = split_args(&clean[after + 1..close]);
                    if args.len() != expected {
                        return false;
                    }
                }
                i += ic.len();
                continue;
            }
        }
        i += 1;
    }
    true
}

/// Parse a simple assignment `<fvar> = <rhs>;` where `<fvar>` is in `float_locals`.
fn parse_float_assign(
    clean: &[char],
    st: &Stmt,
    float_locals: &BTreeSet<String>,
) -> Option<(String, String)> {
    let mut i = st.start;
    if i >= st.semi || !is_ident_start(clean[i]) {
        return None;
    }
    while i < st.semi && is_ident_char(clean[i]) {
        i += 1;
    }
    let var = slice_str(clean, st.start, i);
    if !float_locals.contains(&var) {
        return None;
    }
    let eq = skip_ws(clean, i, st.semi);
    if eq >= st.semi || clean[eq] != '=' || (eq + 1 < st.semi && clean[eq + 1] == '=') {
        return None;
    }
    let rhs_lo = skip_ws(clean, eq + 1, st.semi);
    let rhs_hi = rskip_ws(clean, rhs_lo, st.semi);
    if rhs_lo >= rhs_hi {
        return None;
    }
    let rhs = slice_str(clean, rhs_lo, rhs_hi);
    // Reject side-effecting RHS.
    if rhs.contains('=') || rhs.contains("++") || rhs.contains("--") || rhs.contains(';') {
        return None;
    }
    Some((var, rhs))
}

fn is_local_decl_stmt(clean: &[char], st: &Stmt) -> bool {
    let s = slice_str(clean, st.start, st.semi);
    if s.contains('(') || s.contains('=') {
        return false;
    }
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() < 2 {
        return false;
    }
    if is_keyword(parts[0]) || matches!(parts[0], "break" | "continue" | "default") {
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

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(v) = view(source, name) else {
        return vec![];
    };
    let body_start = v.opening + 1;
    let body_end = v.end.saturating_sub(1);
    if body_start >= body_end {
        return vec![];
    }
    // Avoid colliding with an already-staged local.
    if count_ident_occurrences(&v.clean, body_start, body_end, TEMP_NAME) > 0 {
        return vec![];
    }

    let stmts = collect_top_stmts(&v.clean, body_start, body_end);
    let float_decls = find_float_locals(&v.clean, &stmts);
    let float_names: BTreeSet<String> = float_decls.iter().map(|d| d.name.clone()).collect();

    let mut sites = Vec::new();
    for (idx, st) in stmts.iter().enumerate() {
        if let Some(site) = parse_call_site(&v.clean, idx, st, &float_names) {
            sites.push(site);
        }
    }
    if sites.is_empty() {
        return vec![];
    }

    let decls = find_callee_decls(&v.clean, v.opening);
    let mut callee_narrow: BTreeMap<String, (usize, BTreeMap<usize, &'static str>)> =
        BTreeMap::new();
    for site in &sites {
        let entry = callee_narrow
            .entry(site.callee.clone())
            .or_insert_with(|| (site.arg_count, BTreeMap::new()));
        if entry.0 == site.arg_count {
            entry.1.insert(site.arg_idx, site.mask_type);
        }
    }

    // Build prototype edits (void for discarded-result callees; narrow param for masked callees).
    let mut narrowed_callees: BTreeSet<String> = BTreeSet::new();
    let mut proto_edits: Vec<(usize, usize, Vec<char>)> = Vec::new();
    for decl in &decls {
        if let Some((arity, pos_map)) = callee_narrow.get(&decl.name) {
            if all_calls_have_arity(&v.clean, body_start, body_end, &decl.name, *arity) {
                let params_trimmed = decl.params_raw.trim();
                let new_params: Option<Vec<String>> = if params_trimmed.is_empty() {
                    Some(
                        (0..*arity)
                            .map(|pos| (*pos_map.get(&pos).unwrap_or(&"s32")).to_string())
                            .collect(),
                    )
                } else {
                    let pchars: Vec<char> = decl.params_raw.chars().collect();
                    let pspans = split_args(&pchars);
                    if pspans.len() == *arity {
                        Some(
                            pspans
                                .into_iter()
                                .enumerate()
                                .map(|(pos, (plo, phi))| {
                                    if let Some(&mty) = pos_map.get(&pos) {
                                        mty.to_string()
                                    } else {
                                        slice_str(&pchars, plo, phi).trim().to_string()
                                    }
                                })
                                .collect(),
                        )
                    } else {
                        None
                    }
                };
                if let Some(params) = new_params {
                    let ret = if is_discarded_callee(&v.clean, body_start, body_end, &decl.name) {
                        if decl.ret_type.starts_with("extern ") {
                            "extern void"
                        } else {
                            "void"
                        }
                    } else {
                        decl.ret_type.as_str()
                    };
                    let repl = format!("{} {}({});", ret, decl.name, params.join(", "));
                    proto_edits.push((decl.start, decl.end, cs(&repl)));
                    narrowed_callees.insert(decl.name.clone());
                    continue;
                }
            }
        }
        if decl.ret_type != "void"
            && decl.ret_type != "extern void"
            && is_discarded_callee(&v.clean, body_start, body_end, &decl.name)
        {
            let repl = if decl.ret_type.starts_with("extern ") {
                format!("extern void {}({});", decl.name, decl.params_raw)
            } else {
                format!("void {}({});", decl.name, decl.params_raw)
            };
            proto_edits.push((decl.start, decl.end, cs(&repl)));
        }
    }

    // Determine indentation and insertion point for the new `s32 __repair_farg;` declaration
    // (after leading local declarations so existing stack arrays keep their frame offsets).
    let decl_indent = stmts
        .first()
        .map(|s| stmt_indent(source, s))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "    ".to_string());
    let insert_pos = decl_insert_pos(&v.clean, &stmts, body_start);

    // Build variant 1: extract masked float arg(s) into `s32 __repair_farg;` + prototype narrowing.
    let mut edits1 = proto_edits.clone();
    edits1.push((
        insert_pos,
        insert_pos,
        cs(&format!("\n{}s32 {};", decl_indent, TEMP_NAME)),
    ));
    for site in &sites {
        let st = &stmts[site.stmt_idx];
        let indent = stmt_indent(source, st);
        let inner = slice_str(source, site.inner_lo, site.inner_hi);
        let arg_repl = if narrowed_callees.contains(&site.callee) {
            TEMP_NAME.to_string()
        } else {
            format!("{} & {}", TEMP_NAME, site.mask_text)
        };
        let call_before = slice_str(source, st.start, site.arg_lo);
        let call_after = slice_str(source, site.arg_hi, st.semi + 1);
        let repl = format!(
            "{} = {};\n{}{}{}{}",
            TEMP_NAME, inner, indent, call_before, arg_repl, call_after
        );
        edits1.push((st.start, st.semi + 1, cs(&repl)));
    }

    let mut out = Vec::new();
    let cand1 = edit(source, &edits1);
    if cand1 != source {
        out.push((cs(FAMILY), cand1));
    }

    // Build variant 2: also inline any immediately preceding float temp `f = rhs;`
    // (single-use or reused across multiple masked call sites) whose only uses in the
    // function body are its declaration, those assignments, and the masked float expressions.
    let mut fvar_candidates: BTreeMap<String, Vec<(usize, usize, String, usize)>> = BTreeMap::new();
    for site in &sites {
        if site.stmt_idx == 0 {
            continue;
        }
        let prev_idx = site.stmt_idx - 1;
        let prev_st = &stmts[prev_idx];
        let Some((fvar, rhs)) = parse_float_assign(&v.clean, prev_st, &float_names) else {
            continue;
        };
        if contains_ident(&rhs, &fvar) {
            continue;
        }
        let uses_in_expr = count_ident_occurrences(&v.clean, site.inner_lo, site.inner_hi, &fvar);
        if uses_in_expr == 0 {
            continue;
        }
        fvar_candidates
            .entry(fvar)
            .or_default()
            .push((site.stmt_idx, prev_idx, rhs, uses_in_expr));
    }

    let mut inline_map: BTreeMap<usize, (usize, String, String)> = BTreeMap::new();
    let mut dead_float_decls: BTreeSet<usize> = BTreeSet::new();
    for (fvar, pairs) in fvar_candidates {
        // Total occurrences in body = 1 (decl) + sum(1 (assign) + uses_in_expr).
        let accounted: usize = 1 + pairs.iter().map(|(_, _, _, u)| 1 + *u).sum::<usize>();
        let total_uses = count_ident_occurrences(&v.clean, body_start, body_end, &fvar);
        if total_uses == accounted {
            for (site_stmt_idx, prev_idx, rhs, _) in pairs {
                inline_map.insert(site_stmt_idx, (prev_idx, fvar.clone(), rhs));
            }
            if let Some(d) = float_decls.iter().find(|d| d.name == fvar) {
                dead_float_decls.insert(d.stmt_idx);
            }
        }
    }

    if !inline_map.is_empty() {
        let mut edits2 = proto_edits;
        let first_dead = dead_float_decls.iter().next().copied();
        if first_dead.is_none() {
            edits2.push((
                insert_pos,
                insert_pos,
                cs(&format!("\n{}s32 {};", decl_indent, TEMP_NAME)),
            ));
        }
        for &decl_idx in &dead_float_decls {
            let st = &stmts[decl_idx];
            let remove_end = if st.semi + 1 < body_end && source[st.semi + 1] == '\n' {
                st.semi + 2
            } else {
                st.semi + 1
            };
            if Some(decl_idx) == first_dead {
                let indent = stmt_indent(source, st);
                let suffix = if st.semi + 1 < body_end && source[st.semi + 1] == '\n' {
                    "\n"
                } else {
                    ""
                };
                edits2.push((
                    st.line_start,
                    remove_end,
                    cs(&format!("{}s32 {};{}", indent, TEMP_NAME, suffix)),
                ));
            } else {
                edits2.push((st.line_start, remove_end, vec![]));
            }
        }
        for site in &sites {
            let st = &stmts[site.stmt_idx];
            let indent = stmt_indent(source, st);
            let mut inner = slice_str(source, site.inner_lo, site.inner_hi);
            if let Some((prev_idx, fvar, rhs)) = inline_map.get(&site.stmt_idx) {
                let prev_st = &stmts[*prev_idx];
                let remove_end =
                    if prev_st.semi + 1 < body_end && source[prev_st.semi + 1] == '\n' {
                        prev_st.semi + 2
                    } else {
                        prev_st.semi + 1
                    };
                edits2.push((prev_st.line_start, remove_end, vec![]));
                inner = replace_ident(&inner, fvar, rhs);
            }
            let arg_repl = if narrowed_callees.contains(&site.callee) {
                TEMP_NAME.to_string()
            } else {
                format!("{} & {}", TEMP_NAME, site.mask_text)
            };
            let call_before = slice_str(source, st.start, site.arg_lo);
            let call_after = slice_str(source, site.arg_hi, st.semi + 1);
            let repl = format!(
                "{} = {};\n{}{}{}{}",
                TEMP_NAME, inner, indent, call_before, arg_repl, call_after
            );
            edits2.push((st.start, st.semi + 1, cs(&repl)));
        }
        let cand2 = edit(source, &edits2);
        if cand2 != source {
            out.push((cs(FAMILY_INLINE), cand2));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_mask_arg_s32_local.variants" => {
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
    fn stages_masked_float_args_narrows_prototypes_and_inlines_temp() {
        let src = cs(
            "s32 set_font();\n\
             s32 set_rgba();\n\
             s32 draw_text();\n\
             s32 measure_text();\n\
             void f(void *arg0) {\n\
                 f32 temp_fv0;\n\
                 set_font(2);\n\
                 set_rgba(0, 0xFF, 0, (s32) (*(f32 *)((s8 *)arg0 + 0x12C) * 255.0f) & 0xFF);\n\
                 draw_text(measure_text(arg0, 1), 10, arg0);\n\
                 temp_fv0 = *(f32 *)((s8 *)arg0 + 0x12C);\n\
                 set_rgba(0, 0xFF, 0, (s32) (temp_fv0 * temp_fv0 * 255.0f) & 0xFF);\n\
                 draw_text(measure_text(arg0, 2), 20, arg0);\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 2);
        assert_eq!(s(&res[0].0), FAMILY);
        assert_eq!(s(&res[1].0), FAMILY_INLINE);

        let v1 = s(&res[0].1);
        assert!(v1.contains("void set_font();"));
        assert!(v1.contains("void set_rgba(s32, s32, s32, u8);"));
        assert!(v1.contains("void draw_text();"));
        assert!(v1.contains("s32 measure_text();"));
        assert!(v1.contains("s32 __repair_farg;"));
        assert!(v1.contains("__repair_farg = *(f32 *)((s8 *)arg0 + 0x12C) * 255.0f;"));
        assert!(v1.contains("set_rgba(0, 0xFF, 0, __repair_farg);"));

        let v2 = s(&res[1].1);
        assert!(!v2.contains("f32 temp_fv0;"));
        assert!(!v2.contains("temp_fv0 ="));
        assert!(v2.contains(
            "__repair_farg = *(f32 *)((s8 *)arg0 + 0x12C) * *(f32 *)((s8 *)arg0 + 0x12C) * 255.0f;"
        ));
    }

    #[test]
    fn ignores_integer_only_masked_call_argument() {
        let src = cs(
            "s32 set_rgba();\n\
             void f(s32 x) {\n\
                 set_rgba(0, 0xFF, 0, (s32)(x * 2) & 0xFF);\n\
             }\n",
        );
        assert!(variants(&src, &cs("f")).is_empty());
    }

    #[test]
    fn handles_typed_prototypes_and_reused_float_temp() {
        let src = cs(
            "s32 set_font(s32);\n\
             s32 set_rgba(s32, s32, s32, s32);\n\
             s32 draw_text(s32, s32, s32 *);\n\
             s32 measure_text(s32 *, s32, s32);\n\
             void f(void *arg0) {\n\
                 s32 sp98[16];\n\
                 f32 t;\n\
                 set_font(2);\n\
                 set_rgba(0, 0xFF, 0, (s32)(*(f32 *)((s8 *)arg0 + 0xB4) * 255.0f) & 0xFF);\n\
                 draw_text(measure_text(arg0, 0, 10), 10, arg0);\n\
                 t = *(f32 *)((s8 *)arg0 + 0xB4);\n\
                 set_rgba(0, 0xFF, 0, (s32)(t * t * 255.0f) & 0xFF);\n\
                 t = *(f32 *)((s8 *)arg0 + 0xB4);\n\
                 set_rgba(0, 0xFF, 0, (s32)(t * t * 255.0f) & 0xFF);\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 2);
        assert_eq!(s(&res[0].0), FAMILY);
        assert_eq!(s(&res[1].0), FAMILY_INLINE);

        let v1 = s(&res[0].1);
        assert!(v1.contains("void set_font(s32);"));
        assert!(v1.contains("void set_rgba(s32, s32, s32, u8);"));
        assert!(v1.contains("void draw_text(s32, s32, s32 *);"));
        assert!(v1.contains("s32 measure_text(s32 *, s32, s32);"));
        assert!(v1.contains("set_rgba(0, 0xFF, 0, __repair_farg);"));
        assert!(v1.find("s32 sp98[16];").unwrap() < v1.find("s32 __repair_farg;").unwrap());

        let v2 = s(&res[1].1);
        assert!(!v2.contains("f32 t;"));
        assert!(!v2.contains("t ="));
        assert!(v2.find("s32 sp98[16];").unwrap() < v2.find("s32 __repair_farg;").unwrap());
        assert_eq!(
            v2.matches("__repair_farg = *(f32 *)((s8 *)arg0 + 0xB4) * *(f32 *)((s8 *)arg0 + 0xB4) * 255.0f;").count(),
            2
        );
    }

    #[test]
    fn does_not_inline_float_temp_used_elsewhere() {
        let src = cs(
            "s32 set_rgba(s32, s32, s32, s32);\n\
             s32 use_f(f32);\n\
             void f(void *arg0) {\n\
                 f32 t;\n\
                 t = *(f32 *)((s8 *)arg0 + 0xB4);\n\
                 set_rgba(0, 0xFF, 0, (s32)(t * t * 255.0f) & 0xFF);\n\
                 use_f(t);\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        assert_eq!(s(&res[0].0), FAMILY);
    }
}
