//! Rust-only repair: rewrite counted `for` and `do`/`while` loops into
//! `for (INIT; ; ) { ... if (NEG_COND) break; }` form.
//!
//! Under IDO 5.3 (`-O2 -mips2`), a counted `for (i = 0; i < 16; i++)` loop places the
//! preheader `move $s0, $zero` right before the loop call (matching the target) but schedules
//! `slti` ahead of `addu` inside the body, whereas `i = 0; do { ... i++; x += step; } while (i < 16);`
//! matches the loop body's `addu`/`slti` order but schedules `move $s0, $zero` two instructions
//! early in the prologue. Rewriting either form as `for (i = 0; ; ) { ... i++; x += step; if (i >= 16) break; }`
//! combines the `for`-header preheader placement with the bottom-tested loop body order
//! (60 -> 0 on an N64 sine-table initializer).
//!
//! Emits up to 8 deduplicated variants per function:
//! - For `for (INIT; COND; STEP) { BODY }` (no `continue` in `BODY`):
//!   1. `STEP;` followed by `if (NEG_COND) break;` at the end of `BODY`.
//!   2. When `BODY` ends with a simple trailing update statement (e.g. `x += step;`),
//!      `STEP;` placed immediately before that trailing update, then `if (NEG_COND) break;`.
//! - For `INIT; do { BODY } while (COND);` (where `INIT` is a simple assignment and `BODY`
//!   has no `continue`):
//!   `for (INIT; ; ) { BODY if (NEG_COND) break; }`.
//!
//! The new loop has no test before its first pass, so a `for` is rewritten only when that test is known to hold: a counter
//! started at a literal and compared with a literal (`i = 0; i < 16`). The compiler drops the test only then too; with
//! `i < n` the body would run once for `n == 0`. `STEP` goes above the trailing update only when the two can trade places.

use super::integer_repair_support::{integer, locals_for, view, written_in, View, IDENT};
use super::loop_tail_step_into_for::commute;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "for_init_break_loop",
    families: &["for_init_break_loop"],
    needs: &["source", "name"],
    order: 165,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "for_init_break_loop";
const MAX_VARIANTS: usize = 8;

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

fn match_keyword(t: &[char], pos: usize, end: usize, kw: &str) -> bool {
    let k: Vec<char> = kw.chars().collect();
    if pos + k.len() > end {
        return false;
    }
    if pos > 0 && is_ident_char(t[pos - 1]) {
        return false;
    }
    if t[pos..pos + k.len()] != k[..] {
        return false;
    }
    if pos + k.len() < end && is_ident_char(t[pos + k.len()]) {
        return false;
    }
    true
}

fn matching_delim(t: &[char], open: usize, end: usize, open_ch: char, close_ch: char) -> Option<usize> {
    if open >= end || t[open] != open_ch {
        return None;
    }
    let mut depth = 0i32;
    let mut i = open;
    while i < end {
        if t[i] == open_ch {
            depth += 1;
        } else if t[i] == close_ch {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn contains_keyword(t: &[char], lo: usize, hi: usize, kw: &str) -> bool {
    let mut i = lo;
    while i < hi {
        if match_keyword(t, i, hi, kw) {
            return true;
        }
        i += 1;
    }
    false
}

fn line_indent(t: &[char], pos: usize) -> String {
    let mut line_start = pos;
    while line_start > 0 && t[line_start - 1] != '\n' {
        line_start -= 1;
    }
    let mut indent_end = line_start;
    while indent_end < pos && matches!(t[indent_end], ' ' | '\t') {
        indent_end += 1;
    }
    t[line_start..indent_end].iter().collect()
}

fn body_indent(t: &[char], body_lo: usize, body_hi: usize, outer: &str) -> String {
    let first = skip_ws(t, body_lo, body_hi);
    if first < body_hi {
        let ind = line_indent(t, first);
        if !ind.is_empty() {
            return ind;
        }
    }
    format!("{outer}    ")
}

/// Negate a simple top-level relational condition (`a < b` -> `a >= b`, etc.),
/// falling back to `!(cond)`.
fn negate_condition(cond_raw: &str) -> String {
    let mut s = cond_raw.trim();
    // Strip one pair of balanced outer parentheses if they wrap the whole condition.
    loop {
        let chars: Vec<char> = s.chars().collect();
        if chars.len() >= 2 && chars[0] == '(' && chars[chars.len() - 1] == ')' {
            if matching_delim(&chars, 0, chars.len(), '(', ')') == Some(chars.len() - 1) {
                s = s[1..s.len() - 1].trim();
                continue;
            }
        }
        break;
    }

    let chars: Vec<char> = s.chars().collect();
    let n = chars.len();
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut found: Option<(usize, usize, &str)> = None;
    let mut i = 0;
    while i < n {
        match chars[i] {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            _ if paren == 0 && bracket == 0 => {
                // Reject compound logical operators at top level.
                if i + 1 < n
                    && ((chars[i] == '&' && chars[i + 1] == '&')
                        || (chars[i] == '|' && chars[i + 1] == '|'))
                {
                    return format!("!({s})");
                }
                if i + 1 < n && chars[i] == '<' && chars[i + 1] == '=' {
                    if found.is_some() {
                        return format!("!({s})");
                    }
                    found = Some((i, i + 2, ">"));
                    i += 2;
                    continue;
                }
                if i + 1 < n && chars[i] == '>' && chars[i + 1] == '=' {
                    if found.is_some() {
                        return format!("!({s})");
                    }
                    found = Some((i, i + 2, "<"));
                    i += 2;
                    continue;
                }
                if i + 1 < n && chars[i] == '=' && chars[i + 1] == '=' {
                    if found.is_some() {
                        return format!("!({s})");
                    }
                    found = Some((i, i + 2, "!="));
                    i += 2;
                    continue;
                }
                if i + 1 < n && chars[i] == '!' && chars[i + 1] == '=' {
                    if found.is_some() {
                        return format!("!({s})");
                    }
                    found = Some((i, i + 2, "=="));
                    i += 2;
                    continue;
                }
                if chars[i] == '<'
                    && !(i > 0 && chars[i - 1] == '<')
                    && !(i + 1 < n && chars[i + 1] == '<')
                {
                    if found.is_some() {
                        return format!("!({s})");
                    }
                    found = Some((i, i + 1, ">="));
                } else if chars[i] == '>'
                    && !(i > 0 && chars[i - 1] == '>')
                    && !(i + 1 < n && chars[i + 1] == '>')
                    && !(i > 0 && chars[i - 1] == '-')
                {
                    if found.is_some() {
                        return format!("!({s})");
                    }
                    found = Some((i, i + 1, "<="));
                } else if matches!(chars[i], '?' | ',' | '=') {
                    // an assignment, a choice or a sequence binds looser than the comparison
                    return format!("!({s})");
                }
            }
            _ => {}
        }
        i += 1;
    }

    if let Some((op_lo, op_hi, inv)) = found {
        let lhs: String = chars[..op_lo].iter().collect();
        let rhs: String = chars[op_hi..].iter().collect();
        format!("{} {} {}", lhs.trim(), inv, rhs.trim())
    } else {
        format!("!({s})")
    }
}

/// The values a local of integer type `kind` holds as written; a counter of unknown type is trusted with 0 to 127.
fn range(kind: &str) -> (i128, i128) {
    let words: Vec<&str> = kind.split_whitespace().collect();
    let unsigned = words.contains(&"unsigned") || words.iter().any(|w| matches!(*w, "u8" | "u16" | "u32"));
    let bits = match () {
        _ if words.contains(&"char") && !unsigned && !words.contains(&"signed") => return (0, 127),
        _ if words.iter().any(|w| matches!(*w, "s8" | "u8" | "char")) => 8,
        _ if words.iter().any(|w| matches!(*w, "s16" | "u16" | "short")) => 16,
        _ if words.iter().any(|w| matches!(*w, "s32" | "u32" | "int" | "long" | "unsigned" | "signed")) => 32,
        _ => return (0, 127),
    };
    // an unsigned word stays inside the signed range, where a comparison with any literal reads the same
    if unsigned { (0, (1i128 << bits.min(31)) - 1) } else { (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1) }
}

/// Whether `cond` surely holds right after `init`: `i = 0` (perhaps among `, p = q`) against `i < 16` or `16 > i`.
fn surely_enters(part: &View, init: &str, cond: &str) -> bool {
    const LITERAL: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";
    let number = |t: &[char]| -> Option<i128> {
        let negative = t.first() == Some(&'-');
        let value = integer(&t[negative as usize..])?;
        // `-1u` is a large number
        if negative { (!t.iter().any(|c| "uU".contains(*c))).then_some(-value) } else { Some(value) }
    };
    let cond = cs(cond);
    let ahead = re(&format!(r"^\s*(?:\(\s*(?:s32|int)\s*\)\s*)?({IDENT})\s*(<=|>=|==|!=|<|>)\s*({LITERAL})\s*$")).search(&cond, 0);
    let behind = re(&format!(r"^\s*({LITERAL})\s*(<=|>=|==|!=|<|>)\s*(?:\(\s*(?:s32|int)\s*\)\s*)?({IDENT})\s*$")).search(&cond, 0);
    let (m, flipped) = match (ahead, behind) {
        (Some(m), _) => (m, false),
        (_, Some(m)) => (m, true),
        _ => return false,
    };
    let group = |k: usize| &cond[m[2 * k].unwrap()..m[2 * k + 1].unwrap()];
    let (counter, bound) = if flipped { (group(3), group(1)) } else { (group(1), group(3)) };
    let op: String = group(2).iter().collect();
    let Some(bound) = number(bound) else { return false };
    let name: String = counter.iter().collect();
    // the counter's last write in the header
    let start = re(&format!(r"^\s*{name}\s*=\s*({LITERAL})\s*$"));
    let (mut value, mut depth, mut piece) = (None, 0i32, vec![]);
    for c in init.chars().chain([',']) {
        depth += "([".contains(c) as i32 - ")]".contains(c) as i32;
        if c != ',' || depth > 0 {
            piece.push(c);
            continue;
        }
        if let Some(m) = start.search(&piece, 0) {
            value = number(&piece[m[2].unwrap()..m[3].unwrap()]);
        } else if written_in(&piece, counter, 0, piece.len()) {
            value = None;
        }
        piece.clear();
    }
    let Some(value) = value else { return false };
    let kind: String = locals_for(part).iter().find(|d| d.name(part) == counter).map_or(String::new(), |d| d.type_(part).iter().collect());
    let (low, high) = range(&kind);
    if value < low || value > high || bound > i32::MAX as i128 || bound < low.min(0) || (bound < 0 && low == 0) {
        return false;
    }
    let (a, b) = if flipped { (bound, value) } else { (value, bound) };
    match op.as_str() {
        "<" => a < b,
        "<=" => a <= b,
        ">" => a > b,
        ">=" => a >= b,
        "==" => a == b,
        _ => a != b,
    }
}

/// Split `for (INIT; COND; STEP)` header interior into `(init, cond, step)` spans.
fn split_for_header(t: &[char], lo: usize, hi: usize) -> Option<((usize, usize), (usize, usize), (usize, usize))> {
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut semis = Vec::new();
    for (idx, &ch) in t[lo..hi].iter().enumerate() {
        match ch {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            ';' if paren == 0 && bracket == 0 => semis.push(lo + idx),
            _ => {}
        }
    }
    if semis.len() != 2 {
        return None;
    }
    Some(((lo, semis[0]), (semis[0] + 1, semis[1]), (semis[1] + 1, hi)))
}

/// Split a brace-enclosed block interior into top-level statement spans (each ending at `;` or `}`).
fn split_top_statements(t: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut stmts = Vec::new();
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut brace = 0i32;
    let mut cur = skip_ws(t, lo, hi);
    let mut i = cur;
    while i < hi {
        match t[i] {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            '{' => brace += 1,
            '}' => {
                brace -= 1;
                if brace == 0 && paren == 0 && bracket == 0 {
                    stmts.push((cur, i + 1));
                    cur = skip_ws(t, i + 1, hi);
                    i = cur;
                    continue;
                }
            }
            ';' if brace == 0 && paren == 0 && bracket == 0 => {
                stmts.push((cur, i + 1));
                cur = skip_ws(t, i + 1, hi);
                i = cur;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    stmts
}

fn is_simple_update_stmt(stmt: &str) -> bool {
    let s = stmt.trim();
    if !s.ends_with(';') || s.contains('{') || s.contains('}') {
        return false;
    }
    for kw in ["if", "for", "while", "do", "switch", "return", "break", "continue", "goto"] {
        if s.starts_with(kw)
            && s.as_bytes()
                .get(kw.len())
                .is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_')
        {
            return false;
        }
    }
    s.contains('=') || s.contains("++") || s.contains("--")
}

/// Find a simple preceding `ident = expr;` statement immediately before `do_pos`.
fn find_preceding_init(clean: &[char], body_lo: usize, do_pos: usize) -> Option<(usize, usize)> {
    let semi_end = rskip_ws(clean, body_lo, do_pos);
    if semi_end <= body_lo || clean[semi_end - 1] != ';' {
        return None;
    }
    let semi_pos = semi_end - 1;
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut i = semi_pos;
    let mut start = body_lo;
    while i > body_lo {
        i -= 1;
        match clean[i] {
            ')' => paren += 1,
            '(' => paren -= 1,
            ']' => bracket += 1,
            '[' => bracket -= 1,
            ';' | '{' | '}' | ':' if paren == 0 && bracket == 0 => {
                start = i + 1;
                break;
            }
            _ => {}
        }
    }
    let stmt_lo = skip_ws(clean, start, semi_pos);
    if stmt_lo >= semi_pos {
        return None;
    }
    // Must begin with `ident =` (not a declaration, `==`, or control keyword).
    let mut id_end = stmt_lo;
    while id_end < semi_pos && is_ident_char(clean[id_end]) {
        id_end += 1;
    }
    if id_end == stmt_lo || clean[stmt_lo].is_ascii_digit() {
        return None;
    }
    let ident: String = clean[stmt_lo..id_end].iter().collect();
    if matches!(
        ident.as_str(),
        "if" | "else" | "for" | "while" | "do" | "return" | "break" | "continue" | "goto" | "switch" | "case"
    ) {
        return None;
    }
    let eq_pos = skip_ws(clean, id_end, semi_pos);
    if eq_pos >= semi_pos || clean[eq_pos] != '=' {
        return None;
    }
    if eq_pos + 1 < semi_pos && clean[eq_pos + 1] == '=' {
        return None;
    }
    Some((stmt_lo, semi_pos))
}

fn push_unique(out: &mut Vec<(Vec<char>, Vec<char>)>, cand: Vec<char>) {
    if out.len() >= MAX_VARIANTS {
        return;
    }
    if !out.iter().any(|(_, existing)| existing == &cand) {
        out.push((cs(FAMILY), cand));
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(v) = view(source, name) else {
        return vec![];
    };
    let clean = &v.clean;
    let body_start = v.opening;
    let body_end = v.end;
    let mut out = Vec::new();

    let mut i = body_start;
    while i < body_end && out.len() < MAX_VARIANTS {
        // 1. Counted `for (INIT; COND; STEP) { BODY }`
        if match_keyword(clean, i, body_end, "for") {
            let lparen = skip_ws(clean, i + 3, body_end);
            if let Some(rparen) = matching_delim(clean, lparen, body_end, '(', ')') {
                let lbrace = skip_ws(clean, rparen + 1, body_end);
                if let Some(rbrace) = matching_delim(clean, lbrace, body_end, '{', '}') {
                    if let Some(((init_lo, init_hi), (cond_lo, cond_hi), (step_lo, step_hi))) =
                        split_for_header(clean, lparen + 1, rparen)
                    {
                        let init_s: String = source[init_lo..init_hi].iter().collect();
                        let cond_s: String = source[cond_lo..cond_hi].iter().collect();
                        let step_s: String = source[step_lo..step_hi].iter().collect();
                        let init_t = init_s.trim();
                        let cond_t = cond_s.trim();
                        let step_t = step_s.trim();
                        if !init_t.is_empty()
                            && !cond_t.is_empty()
                            && !step_t.is_empty()
                            && surely_enters(&v, &clean[init_lo..init_hi].iter().collect::<String>(), &clean[cond_lo..cond_hi].iter().collect::<String>())
                            && !contains_keyword(clean, lbrace + 1, rbrace, "continue")
                        {
                            let outer = line_indent(source, i);
                            let inner = body_indent(source, lbrace + 1, rbrace, &outer);
                            let neg = negate_condition(cond_t);
                            let body_raw: String = source[lbrace + 1..rbrace].iter().collect();
                            let body_trimmed = body_raw.trim_end();

                            // Variant A: step at end of body, then `if (neg) break;`
                            let repl_a = format!(
                                "for ({init_t}; ; ) {{{body_trimmed}\n{inner}{step_t};\n{inner}if ({neg}) break;\n{outer}}}"
                            );
                            let mut cand_a = Vec::with_capacity(source.len() + 64);
                            cand_a.extend_from_slice(&source[..i]);
                            cand_a.extend_from_slice(&cs(&repl_a));
                            cand_a.extend_from_slice(&source[rbrace + 1..]);
                            push_unique(&mut out, cand_a);

                            // Variant B: if body has >=2 statements and ends with a simple update,
                            // place `step;` immediately before the trailing update.
                            let stmts = split_top_statements(clean, lbrace + 1, rbrace);
                            if stmts.len() >= 2 {
                                let (last_lo, last_hi) = stmts[stmts.len() - 1];
                                let last_s: String = source[last_lo..last_hi].iter().collect();
                                let updates = is_simple_update_stmt(&last_s);
                                let last_clean: String = clean[last_lo..last_hi - 1].iter().collect();
                                if updates && commute(&v, &clean[step_lo..step_hi].iter().collect::<String>(), &last_clean) {
                                    let prefix_raw: String = source[lbrace + 1..last_lo].iter().collect();
                                    let prefix_trimmed = prefix_raw.trim_end();
                                    let last_trimmed = last_s.trim();
                                    let repl_b = format!(
                                        "for ({init_t}; ; ) {{{prefix_trimmed}\n{inner}{step_t};\n{inner}{last_trimmed}\n{inner}if ({neg}) break;\n{outer}}}"
                                    );
                                    let mut cand_b = Vec::with_capacity(source.len() + 64);
                                    cand_b.extend_from_slice(&source[..i]);
                                    cand_b.extend_from_slice(&cs(&repl_b));
                                    cand_b.extend_from_slice(&source[rbrace + 1..]);
                                    push_unique(&mut out, cand_b);
                                }
                            }
                        }
                    }
                }
            }
            i += 3;
            continue;
        }

        // 2. `INIT; do { BODY } while (COND);`
        if match_keyword(clean, i, body_end, "do") {
            let lbrace = skip_ws(clean, i + 2, body_end);
            if let Some(rbrace) = matching_delim(clean, lbrace, body_end, '{', '}') {
                let while_pos = skip_ws(clean, rbrace + 1, body_end);
                if match_keyword(clean, while_pos, body_end, "while") {
                    let lparen = skip_ws(clean, while_pos + 5, body_end);
                    if let Some(rparen) = matching_delim(clean, lparen, body_end, '(', ')') {
                        let semi = skip_ws(clean, rparen + 1, body_end);
                        if semi < body_end
                            && clean[semi] == ';'
                            && !contains_keyword(clean, lbrace + 1, rbrace, "continue")
                        {
                            if let Some((init_lo, init_hi)) = find_preceding_init(clean, body_start, i) {
                                let init_s: String = source[init_lo..init_hi].iter().collect();
                                let cond_s: String = source[lparen + 1..rparen].iter().collect();
                                let init_t = init_s.trim();
                                let cond_t = cond_s.trim();
                                if !init_t.is_empty() && !cond_t.is_empty() && cond_t != "0" {
                                    let outer = line_indent(source, init_lo);
                                    let inner = body_indent(source, lbrace + 1, rbrace, &outer);
                                    let neg = negate_condition(cond_t);
                                    let body_raw: String = source[lbrace + 1..rbrace].iter().collect();
                                    let body_trimmed = body_raw.trim_end();
                                    let repl = format!(
                                        "for ({init_t}; ; ) {{{body_trimmed}\n{inner}if ({neg}) break;\n{outer}}}"
                                    );
                                    let mut cand = Vec::with_capacity(source.len() + 64);
                                    cand.extend_from_slice(&source[..init_lo]);
                                    cand.extend_from_slice(&cs(&repl));
                                    cand.extend_from_slice(&source[semi + 1..]);
                                    push_unique(&mut out, cand);
                                }
                            }
                        }
                    }
                }
            }
            i += 2;
            continue;
        }

        i += 1;
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "for_init_break_loop.variants" => {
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
    fn rewrites_counted_for_with_trailing_update_before_and_after_step() {
        let src = cs(r#"f32 sinf(f32);
extern f32 tbl[];
void f(void) {
    s16 i;
    f32 x = 0.0f;
    for (i = 0; i < 16; i++) {
        tbl[i] = sinf(x);
        x += 0.09817477f;
    }
    tbl[16] = 1.0f;
}
"#);
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 2);
        assert_eq!(s(&res[0].0), FAMILY);
        let v0 = s(&res[0].1);
        let v1 = s(&res[1].1);
        assert!(v0.contains("for (i = 0; ; )"));
        assert!(v0.contains("if (i >= 16) break;"));
        // Second variant places `i++;` before `x += 0.09817477f;`.
        assert!(v1.contains("i++;\n        x += 0.09817477f;\n        if (i >= 16) break;"));
    }

    #[test]
    fn rewrites_init_and_do_while_into_for_init_break() {
        let src = cs(
            "f32 sinf(f32);\n\
             extern f32 tbl[];\n\
             void f(void) {\n\
                 s16 i;\n\
                 f32 x = 0.0f;\n\
                 i = 0;\n\
                 do {\n\
                     tbl[i] = sinf(x);\n\
                     i++;\n\
                     x += 0.09817477f;\n\
                 } while (i < 16);\n\
                 tbl[16] = 1.0f;\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let v0 = s(&res[0].1);
        assert!(v0.contains("for (i = 0; ; )"));
        assert!(v0.contains("if (i >= 16) break;"));
        assert!(!v0.contains("do {"));
    }

    fn headers(decl: &str, header: &str, last: &str) -> usize {
        variants(&cs(&format!("void f(s32 n) {{\n    {decl} i;\n    s32 v;\n\n    for ({header}) {{\n        g(v);\n        {last}\n    }}\n}}\n")), &cs("f")).len()
    }

    #[test]
    fn a_for_loses_its_first_test_only_when_that_test_holds() {
        for (decl, header) in [
            ("s32", "i = 0; i < 4; i++"),
            ("s32", "i = 3; i >= 0; i--"),
            ("s32", "i = 0, v = 7; i != 4; i++"),
            ("s32", "i = 0; 4 > i; i++"),
            ("u8", "i = 200; i > 0x10; i--"),
            ("s16", "i = -2; i < -1; i++"),
        ] {
            assert_eq!(headers(decl, header, "h(v);"), 1, "{decl} {header}");
        }
        for (decl, header) in [
            ("s32", "i = 0; i < n; i++"),
            ("s32", "i = n; i < 4; i++"),
            ("s32", "i = 4; i < 4; i++"),
            ("s32", "i = 0, i += n; i < 4; i++"),
            ("s32", "v = 0; i < 4; i++"),
            ("u32", "i = -1; i < 4; i++"),
            ("s8", "i = 200; i > 4; i--"),
            ("s32", "i = 0; i < 4 && n; i++"),
        ] {
            assert_eq!(headers(decl, header, "h(v);"), 0, "{decl} {header}");
        }
    }

    #[test]
    fn the_step_passes_only_an_update_that_does_not_read_the_counter() {
        assert_eq!(headers("s32", "i = 0; i < 4; i++", "v += 3;"), 2);
        assert_eq!(headers("s32", "i = 0; i < 4; i++", "v += i;"), 1);
        assert_eq!(headers("s32", "i = 0; i < 4; i++", "tbl[i] = 5;"), 1);
    }

    #[test]
    fn a_looser_operator_is_negated_whole() {
        assert_eq!(negate_condition("k = i < n"), "!(k = i < n)");
        assert_eq!(negate_condition("i < 2 ? n : 0"), "!(i < 2 ? n : 0)");
        assert_eq!(negate_condition("(k = g()) < n"), "(k = g()) >= n");
        assert_eq!(negate_condition("p->a[i] <= 3"), "p->a[i] > 3");
    }

    #[test]
    fn skips_continue_and_already_infinite_for_loops() {
        let src = cs(
            "void f(s32 *a) {\n\
                 s32 i;\n\
                 for (i = 0; ; ) {\n\
                     if (i >= 4) break;\n\
                     i++;\n\
                 }\n\
                 for (i = 0; i < 4; i++) {\n\
                     if (a[i] == 0) continue;\n\
                     a[i] = 1;\n\
                 }\n\
             }\n",
        );
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
