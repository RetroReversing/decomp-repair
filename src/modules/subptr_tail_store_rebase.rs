//! Rebase trailing raw-offset stores from a parent pointer `base` onto an already-computed
//! constant-offset sub-pointer `sub = (T *)(base + K)`.
//!
//! Matched on `func_802341E0` (`initSpriteFromDataset`) in Aero Fighters Assault
//! (`ido-5.3 -O2 -mips2 -G 0 -non_shared -Xcpluscomm -Wab,-r4300_mul`, 177 instructions):
//! 195 -> 0 in a single step.
//!
//! When a function initializes an embedded sub-struct via a constant-offset pointer
//! (`d = (s16 *)(arg0 + 0x18);`), earlier drafts or manual edits can misattribute
//! `off($v0)` stores in the tail back to `arg0 + off` instead of `(u8 *)d + off`
//! (e.g. `arg0[0x18] = 0xFF;`, `*(s32 *)(arg0 + 0x20) = 0;`, `*(f32 *)(arg0 + 8) = 1.0f;`),
//! mixing `$a2`-based and `$v0`-based stores and scrambling constant-setup order.
//! Rewriting those post-assignment `base` stores onto `sub` at the same offset (and
//! sorting any out-of-order contiguous same-value byte-store run into ascending offset
//! order) restores the sub-pointer base in one combined child.

use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "subptr_tail_store_rebase";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 215,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_ident(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && (b[0].is_ascii_alphabetic() || b[0] == b'_') && b.iter().all(|&c| is_ident_char(c))
}

fn balanced(s: &str) -> bool {
    let mut depth = 0i32;
    for ch in s.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn unwrap_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if t.starts_with('(') && t.ends_with(')') && balanced(&t[1..t.len() - 1]) {
            s = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

fn parse_int(s: &str) -> Option<i64> {
    let t = unwrap_parens(s).trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(rest) = t.strip_prefix("-0x").or_else(|| t.strip_prefix("-0X")) {
        i64::from_str_radix(rest, 16).ok().map(|v| -v)
    } else if let Some(rest) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(rest, 16).ok()
    } else {
        t.parse::<i64>().ok()
    }
}

fn strip_leading_cast(mut s: &str) -> &str {
    loop {
        let t = unwrap_parens(s);
        if !t.starts_with('(') {
            return t;
        }
        let mut depth = 0i32;
        let mut close = None;
        for (i, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(c) = close else { return t };
        let inside = t[1..c].trim();
        let after = t[c + 1..].trim();
        if !after.is_empty() && inside.contains('*') {
            s = after;
        } else {
            return t;
        }
    }
}

/// Parse `sub = (T *)(base + K)` or `sub = (u8 *)base + K` with nonzero constant `K`.
/// Returns `(sub, base)`.
fn parse_subptr_assign(stmt: &str) -> Option<(String, String)> {
    let body = stmt.trim().strip_suffix(';')?;
    let eq = find_assign_eq(body)?;
    let lhs = body[..eq].trim();
    let rhs = body[eq + 1..].trim();
    if !is_ident(lhs) {
        return None;
    }
    let inner = strip_leading_cast(rhs);
    let plus = find_top_plus(inner)?;
    let left = strip_leading_cast(&inner[..plus]);
    let right = inner[plus + 1..].trim();
    if !is_ident(left) || left == lhs {
        return None;
    }
    let k = parse_int(right)?;
    if k == 0 {
        return None;
    }
    Some((lhs.to_string(), left.to_string()))
}

fn find_assign_eq(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0i32;
    for i in 0..b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { b[i - 1] } else { b' ' };
                let next = b.get(i + 1).copied().unwrap_or(b' ');
                if !matches!(prev, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'&' | b'|' | b'^' | b'%')
                    && next != b'='
                {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn find_top_plus(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0i32;
    let mut found = None;
    for i in 0..b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'+' if depth == 0 && i > 0 => {
                let prev = b[i - 1];
                let next = b.get(i + 1).copied().unwrap_or(b' ');
                if prev != b'+' && next != b'+' {
                    found = Some(i);
                }
            }
            _ => {}
        }
    }
    found
}

fn mentions_sub_store(text: &str, sub: &str) -> bool {
    // Look for `sub[` or `sub->` or `sub +` followed later by `=` in a statement.
    let pat_idx = format!("{sub}[");
    let pat_arr = format!("{sub}->");
    text.contains(&pat_idx) || text.contains(&pat_arr)
}

fn sub_reassigned(text: &str, sub: &str) -> bool {
    for stmt in text.split([';', '{', '}']) {
        let t = stmt.trim();
        if let Some(eq) = find_assign_eq(t) {
            if t[..eq].trim() == sub {
                return true;
            }
        }
    }
    false
}

/// Information about a single semicolon-terminated statement in the tail.
struct StmtSpan {
    start: usize,
    end: usize, // inclusive of ';'
    rebased: Option<String>,
    /// If this is a byte-index store `base[OFF] = RHS;`, record `(off, rhs)` for run sorting.
    byte_store: Option<(i64, String)>,
}

/// Try to rewrite a single statement `stmt` (trimmed, ending with `;`) from `base` onto `sub`.
fn rewrite_base_store(stmt: &str, base: &str, sub: &str) -> Option<(String, Option<(i64, String)>)> {
    let body = stmt.trim().strip_suffix(';')?;
    let eq = find_assign_eq(body)?;
    let lhs = body[..eq].trim();
    let rhs = body[eq + 1..].trim();
    if rhs.is_empty() {
        return None;
    }

    // Form 1: `base[OFF] = RHS`
    if let Some(rest) = lhs.strip_prefix(base) {
        let rest = rest.trim_start();
        if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if let Some(off) = parse_int(inner) {
                let new_stmt = format!("((u8 *){sub})[{}] = {rhs};", inner.trim());
                return Some((new_stmt, Some((off, rhs.to_string()))));
            }
        }
    }

    // Form 2: `M2C_FIELD(base, T *, OFF) = RHS`
    if let Some(inner) = lhs.strip_prefix("M2C_FIELD(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() == 3 && parts[0].trim() == base && parse_int(parts[2].trim()).is_some() {
            let new_stmt = format!(
                "M2C_FIELD({sub}, {}, {}) = {rhs};",
                parts[1].trim(),
                parts[2].trim()
            );
            return Some((new_stmt, None));
        }
    }

    // Form 3: `*(T *)(base + OFF) = RHS` or `*(T *)((u8 *)base + OFF) = RHS`
    if let Some(after_star) = lhs.strip_prefix('*') {
        let after_star = unwrap_parens(after_star);
        if after_star.starts_with('(') {
            let mut depth = 0i32;
            let mut close = None;
            for (i, ch) in after_star.char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(c) = close {
                let cast = after_star[1..c].trim();
                let ptr_expr = after_star[c + 1..].trim();
                if cast.contains('*') && !ptr_expr.is_empty() {
                    let inner = unwrap_parens(ptr_expr);
                    if let Some(plus) = find_top_plus(inner) {
                        let left = strip_leading_cast(&inner[..plus]);
                        let right = inner[plus + 1..].trim();
                        if left == base && parse_int(right).is_some() {
                            let new_stmt = format!("*({cast})((u8 *){sub} + {right}) = {rhs};");
                            return Some((new_stmt, None));
                        }
                    }
                }
            }
        }
    }

    None
}

/// Scan semicolon-delimited statements inside `clean[from..to]`.
fn scan_statements(clean: &str, from: usize, to: usize, base: &str, sub: &str) -> Vec<StmtSpan> {
    let b = clean.as_bytes();
    let mut out = Vec::new();
    let mut cur = from;
    let mut paren = 0i32;
    let mut i = from;
    while i < to {
        match b[i] {
            b'(' | b'[' => paren += 1,
            b')' | b']' => paren -= 1,
            b'{' | b'}' if paren == 0 => {
                cur = i + 1;
            }
            b';' if paren == 0 => {
                let raw = &clean[cur..=i];
                let lead = raw.len() - raw.trim_start().len();
                let start = cur + lead;
                let end = i + 1;
                let stmt = &clean[start..end];
                let (rebased, byte_store) = match rewrite_base_store(stmt, base, sub) {
                    Some((s, bs)) => (Some(s), bs),
                    None => (None, None),
                };
                out.push(StmtSpan {
                    start,
                    end,
                    rebased,
                    byte_store,
                });
                cur = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn build_rebased(text: &str, stmts: &[StmtSpan], sort_byte_runs: bool) -> Option<(String, bool)> {
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut sorted_any = false;
    let mut idx = 0;
    while idx < stmts.len() {
        if sort_byte_runs && stmts[idx].byte_store.is_some() {
            let rhs = &stmts[idx].byte_store.as_ref().unwrap().1;
            let mut end_idx = idx + 1;
            while end_idx < stmts.len() {
                let Some((_, ref next_rhs)) = stmts[end_idx].byte_store else {
                    break;
                };
                if next_rhs != rhs {
                    break;
                }
                // Only group statements separated solely by whitespace.
                if !text[stmts[end_idx - 1].end..stmts[end_idx].start].trim().is_empty() {
                    break;
                }
                end_idx += 1;
            }
            if end_idx - idx >= 2 {
                let mut order: Vec<usize> = (idx..end_idx).collect();
                order.sort_by_key(|&k| stmts[k].byte_store.as_ref().unwrap().0);
                let is_reordered = order.iter().enumerate().any(|(pos, &k)| k != idx + pos);
                if is_reordered {
                    sorted_any = true;
                }
                for (pos, &k) in order.iter().enumerate() {
                    let target = &stmts[idx + pos];
                    let rep = stmts[k].rebased.clone().unwrap();
                    edits.push((target.start, target.end, rep));
                }
                idx = end_idx;
                continue;
            }
        }
        if let Some(ref rep) = stmts[idx].rebased {
            edits.push((stmts[idx].start, stmts[idx].end, rep.clone()));
        }
        idx += 1;
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(text.len() + edits.len() * 16);
    let mut at = 0;
    for (s, e, rep) in edits {
        if s < at {
            return None;
        }
        out.push_str(&text[at..s]);
        out.push_str(&rep);
        at = e;
    }
    out.push_str(&text[at..]);
    Some((out, sorted_any))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(span) = find(source, name) else {
        return vec![];
    };
    let text: String = source.iter().collect();
    let clean: String = blank(source).iter().collect();
    if !text.is_ascii() || clean.len() != text.len() {
        return vec![];
    }
    let end = span.1.min(clean.len());
    let Some(opening) = clean[span.0..end].find('{').map(|p| span.0 + p) else {
        return vec![];
    };

    // Find all `sub = (T *)(base + K);` assignments in the function body.
    let mut assignments: Vec<(usize, String, String)> = Vec::new();
    let b = clean.as_bytes();
    let mut cur = opening + 1;
    let mut paren = 0i32;
    let mut i = opening + 1;
    while i < end {
        match b[i] {
            b'(' | b'[' => paren += 1,
            b')' | b']' => paren -= 1,
            b'{' | b'}' if paren == 0 => cur = i + 1,
            b';' if paren == 0 => {
                let stmt = &clean[cur..=i];
                if let Some((sub, base)) = parse_subptr_assign(stmt) {
                    assignments.push((i + 1, sub, base));
                }
                cur = i + 1;
            }
            _ => {}
        }
        i += 1;
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut push = |child: String| {
        let c = cs(&child);
        if c != source && !out.iter().any(|(_, existing)| *existing == c) {
            out.push((cs(FAMILY), c));
        }
    };

    for (after_pos, sub, base) in assignments {
        let tail = &clean[after_pos..end];
        if !mentions_sub_store(tail, &sub) || sub_reassigned(tail, &sub) {
            continue;
        }
        let stmts = scan_statements(&clean, after_pos, end, &base, &sub);
        if let Some((rebased_sorted, sorted_any)) = build_rebased(&text, &stmts, true) {
            push(rebased_sorted);
            if sorted_any {
                if let Some((rebased_unsorted, _)) = build_rebased(&text, &stmts, false) {
                    push(rebased_unsorted);
                }
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "subptr_tail_store_rebase.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"void func_802341E0(u8 *arg0, s32 arg1) {
    s16 *d;

    *(s16 *)(arg0 + 4) = 1;
    d = (s16 *)(arg0 + 0x18);
    d[8] = 0;
    d[9] = 0;
    d[11] = 0x1234;
    arg0[0x18] = 0xFF; arg0[0x1A] = 0xFF; arg0[0x19] = 0xFF; arg0[0x1B] = 0xFF;
    d[14] = 0;
    d[15] = 0;
    *(s32 *)(arg0 + 0x20) = 0;
    *(s16 *)(arg0 + 0x40) = 0;
    *(s16 *)(arg0 + 0x42) = 0;
    *(f32 *)(arg0 + 8) = 1.0f;
    *(f32 *)(arg0 + 0xC) = 1.0f;
}
"#;

    #[test]
    fn rebases_tail_stores_and_sorts_byte_run() {
        let kids = variants(&cs(SAMPLE), &cs("func_802341E0"));
        assert_eq!(kids.len(), 2);
        let first: String = kids[0].1.iter().collect();
        // Store before `d = (s16 *)(arg0 + 0x18)` must remain on arg0.
        assert!(first.contains("*(s16 *)(arg0 + 4) = 1;"), "{first}");
        // Tail stores are rebased onto d, with byte run sorted 0x18..0x1B.
        assert!(
            first.contains("((u8 *)d)[0x18] = 0xFF; ((u8 *)d)[0x19] = 0xFF; ((u8 *)d)[0x1A] = 0xFF; ((u8 *)d)[0x1B] = 0xFF;"),
            "{first}"
        );
        assert!(first.contains("*(s32 *)((u8 *)d + 0x20) = 0;"), "{first}");
        assert!(first.contains("*(s16 *)((u8 *)d + 0x40) = 0;"), "{first}");
        assert!(first.contains("*(s16 *)((u8 *)d + 0x42) = 0;"), "{first}");
        assert!(first.contains("*(f32 *)((u8 *)d + 8) = 1.0f;"), "{first}");
        assert!(first.contains("*(f32 *)((u8 *)d + 0xC) = 1.0f;"), "{first}");
    }

    #[test]
    fn skips_when_subptr_unused_or_reassigned() {
        let unused = "void f(u8 *arg0) {\n    s16 *d = (s16 *)(arg0 + 0x18);\n    *(s32 *)(arg0 + 0x20) = 0;\n}\n";
        assert!(variants(&cs(unused), &cs("f")).is_empty());

        let reassigned = "void f(u8 *arg0) {\n    s16 *d;\n    d = (s16 *)(arg0 + 0x18);\n    d[0] = 1;\n    d = (s16 *)(arg0 + 0x30);\n    *(s32 *)(arg0 + 0x20) = 0;\n}\n";
        assert!(variants(&cs(reassigned), &cs("f")).is_empty());
    }
}
