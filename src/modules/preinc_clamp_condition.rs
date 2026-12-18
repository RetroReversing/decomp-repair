//! Rust-only repair: fold a spilled/expanded byte increment-and-clamp sequence into a pre-increment
//! condition (`if (++L >= K) { L--; }`), optionally paired with an empty-then `else` inversion
//! (`if (++L < K) {} else { L--; }`) or converting a following `if (L == M)` into a single-case
//! `switch (L) { case M: ... break; }`.
//!
//! Under IDO 7.1 `-O2`, m2c and previous-agent drafts often expand a clamped `u8` counter into
//! temporaries (`int temp; temp = *(u8 *)(...); temp += 1; c = temp; *(u8 *)(...) = c; if ((... & 0xFF) >= 4) { c = (c - 1) & 0xFF; *(u8 *)(...) = c; } if ((c & 0xFF) == 3) { ... }`).
//! The extra `int temp` shifts spilled locals on the stack (e.g. `0x28($sp)` instead of `0x2c($sp)`)
//! and emits an extra `andi 0xff` after the decrement. Folding the increment into `if (++(L) >= K) { (L)--; }`
//! removes the extra stack slot and `andi` (152 -> 55 on `func_8029DDD8` in Aero Fighters Assault),
//! leaving only an IDO UOPT `$v0`/`$v1` register swap between the base address and the CSE'd byte value.
//! Pairing the fold with either a single-case `switch (L) { case M: ... break; }` or an empty-then
//! `if (++(L) < K) {} else { (L)--; }` flips the UOPT register allocation and matches byte-identically
//! (55 -> 0; hypothesis from measured IDO 7.1 `-O2` output, IDO has no public source).
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "preinc_clamp_condition";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "preinc_clamp_condition",
    families: &["preinc_clamp_condition"],
    needs: &["source", "name"],
    order: 1515,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_') && chars.all(is_ident_char)
}

fn strip_outer_parens(s: &str) -> &str {
    let mut cur = s.trim();
    loop {
        if !(cur.starts_with('(') && cur.ends_with(')')) {
            return cur;
        }
        let mut depth = 0i32;
        let mut closes_at_end = true;
        for (idx, c) in cur.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && idx + 1 < cur.len() {
                        closes_at_end = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if closes_at_end && depth == 0 {
            cur = cur[1..cur.len() - 1].trim();
        } else {
            return cur;
        }
    }
}

/// Remove trailing `& 0xFF` / `& 0xff` / `& 255` mask at top-level parenthesis depth.
fn strip_u8_mask(s: &str) -> &str {
    let cur = strip_outer_parens(s);
    let mut depth = 0i32;
    let bytes = cur.as_bytes();
    let mut i = bytes.len();
    while i > 0 {
        i -= 1;
        match bytes[i] {
            b')' | b']' => depth += 1,
            b'(' | b'[' => depth -= 1,
            b'&' if depth == 0 => {
                // Make sure it's bitwise `&`, not `&&`.
                if (i > 0 && bytes[i - 1] == b'&') || (i + 1 < bytes.len() && bytes[i + 1] == b'&') {
                    continue;
                }
                let rhs = strip_outer_parens(&cur[i + 1..]);
                if rhs.eq_ignore_ascii_case("0xff")
                    || rhs.eq_ignore_ascii_case("0xffu")
                    || rhs == "255"
                    || rhs == "255U"
                {
                    return strip_outer_parens(&cur[..i]);
                }
            }
            _ => {}
        }
    }
    cur
}

fn norm_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_id = false;
    let mut pending_space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            pending_space = true;
            continue;
        }
        let cur_id = is_ident_char(c);
        if pending_space && prev_id && cur_id {
            out.push(' ');
        }
        out.push(c);
        prev_id = cur_id;
        pending_space = false;
    }
    out
}

fn same_expr(a: &str, b: &str) -> bool {
    norm_ws(strip_outer_parens(a)) == norm_ws(strip_outer_parens(b))
}

/// Find matching closing delimiter for `open` at `pos`.
fn matching_close(clean: &[char], pos: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0i32;
    for i in pos..clean.len() {
        if clean[i] == open {
            depth += 1;
        } else if clean[i] == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Top-level statement item inside a `{ ... }` block.
#[derive(Clone, Debug)]
enum Item {
    Simple { start: usize, end: usize }, // up to and including ';'
    If {
        start: usize,
        cond_start: usize,
        cond_end: usize,
        body_open: usize,
        body_close: usize,
        has_else: bool,
    },
    Other { start: usize, end: usize },
}

impl Item {
    fn start(&self) -> usize {
        match *self {
            Item::Simple { start, .. } | Item::If { start, .. } | Item::Other { start, .. } => start,
        }
    }
    fn end(&self) -> usize {
        match *self {
            Item::Simple { end, .. } | Item::Other { end, .. } => end,
            Item::If { body_close, .. } => body_close + 1,
        }
    }
}

fn skip_ws(clean: &[char], mut i: usize, to: usize) -> usize {
    while i < to && clean[i].is_whitespace() {
        i += 1;
    }
    i
}

fn word_at(clean: &[char], i: usize, to: usize, word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    if i + w.len() > to {
        return false;
    }
    if i > 0 && is_ident_char(clean[i - 1]) {
        return false;
    }
    if clean[i..i + w.len()] != w[..] {
        return false;
    }
    if i + w.len() < to && is_ident_char(clean[i + w.len()]) {
        return false;
    }
    true
}

fn parse_block_items(clean: &[char], from: usize, to: usize) -> Vec<Item> {
    let mut items = Vec::new();
    let mut i = skip_ws(clean, from, to);
    while i < to {
        if clean[i] == ';' {
            i = skip_ws(clean, i + 1, to);
            continue;
        }
        if word_at(clean, i, to, "if") {
            let p = skip_ws(clean, i + 2, to);
            if p < to && clean[p] == '(' {
                if let Some(p_end) = matching_close(clean, p, '(', ')') {
                    let b = skip_ws(clean, p_end + 1, to);
                    if b < to && clean[b] == '{' {
                        if let Some(b_end) = matching_close(clean, b, '{', '}') {
                            let after = skip_ws(clean, b_end + 1, to);
                            let has_else = word_at(clean, after, to, "else");
                            items.push(Item::If {
                                start: i,
                                cond_start: p + 1,
                                cond_end: p_end,
                                body_open: b,
                                body_close: b_end,
                                has_else,
                            });
                            i = after;
                            if has_else {
                                // Skip past else branch as an Other item so we don't misparse it.
                                let eb = skip_ws(clean, after + 4, to);
                                if eb < to && clean[eb] == '{' {
                                    if let Some(eb_end) = matching_close(clean, eb, '{', '}') {
                                        items.push(Item::Other { start: after, end: eb_end + 1 });
                                        i = skip_ws(clean, eb_end + 1, to);
                                        continue;
                                    }
                                }
                            }
                            continue;
                        }
                    }
                }
            }
        }
        // Scan to next `;` or `{ ... }` at depth 0.
        let start = i;
        let mut depth_p = 0i32;
        while i < to {
            match clean[i] {
                '(' | '[' => depth_p += 1,
                ')' | ']' => depth_p -= 1,
                ';' if depth_p == 0 => {
                    items.push(Item::Simple { start, end: i + 1 });
                    i = skip_ws(clean, i + 1, to);
                    break;
                }
                '{' if depth_p == 0 => {
                    if let Some(close) = matching_close(clean, i, '{', '}') {
                        items.push(Item::Other { start, end: close + 1 });
                        i = skip_ws(clean, close + 1, to);
                        break;
                    } else {
                        i = to;
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        if i >= to && items.last().is_none_or(|it| it.end() <= start) {
            break;
        }
    }
    items
}

/// Split `lhs = rhs` at top-level `=` (not `==`, `!=`, `<=`, `>=`, `+=`, `-=`, etc.).
fn split_assign(s: &str) -> Option<(&str, &str)> {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    for i in 0..bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { bytes[i - 1] } else { 0 };
                let next = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
                if matches!(prev, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^')
                    || next == b'='
                {
                    continue;
                }
                return Some((s[..i].trim(), s[i + 1..].trim()));
            }
            _ => {}
        }
    }
    None
}

/// Split a top-level comparison `lhs OP rhs` where OP is one of `>=`, `>`, `<=`, `<`, `==`.
fn split_compare(s: &str) -> Option<(&str, &str, &str)> {
    let cur = strip_outer_parens(s);
    let bytes = cur.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'>' | b'<' | b'=' if depth == 0 => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'=' {
                    let op = &cur[i..i + 2];
                    if matches!(op, ">=" | "<=" | "==") {
                        return Some((cur[..i].trim(), op, cur[i + 2..].trim()));
                    }
                } else if bytes[i] == b'>' || bytes[i] == b'<' {
                    // Skip `->`, `<<`, `>>`
                    let prev = if i > 0 { bytes[i - 1] } else { 0 };
                    let next = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
                    if prev == b'-' || next == bytes[i] || prev == bytes[i] {
                        i += 1;
                        continue;
                    }
                    return Some((cur[..i].trim(), &cur[i..i + 1], cur[i + 1..].trim()));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Check if `stmt` (without `;`) is a plain scalar declaration like `int temp` or `u8 temp`.
fn parse_simple_decl(s: &str) -> Option<String> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() == 2
        && matches!(parts[0], "int" | "s32" | "u32" | "s16" | "u16" | "s8" | "u8" | "char")
        && is_ident(parts[1])
    {
        return Some(parts[1].to_string());
    }
    if parts.len() == 3
        && parts[0] == "unsigned"
        && matches!(parts[1], "char" | "short" | "int")
        && is_ident(parts[2])
    {
        return Some(parts[2].to_string());
    }
    None
}

/// Check if `stmt` is `expr + 1` or `1 + expr`, returning `expr`.
fn strip_plus_one(s: &str) -> Option<&str> {
    let cur = strip_outer_parens(s);
    let bytes = cur.as_bytes();
    let mut depth = 0i32;
    for i in 0..bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'+' if depth == 0 => {
                if (i > 0 && bytes[i - 1] == b'+') || (i + 1 < bytes.len() && bytes[i + 1] == b'+') {
                    continue;
                }
                let lhs = cur[..i].trim();
                let rhs = cur[i + 1..].trim();
                if rhs == "1" || rhs == "1U" || rhs == "1u" {
                    return Some(lhs);
                }
                if lhs == "1" || lhs == "1U" || lhs == "1u" {
                    return Some(rhs);
                }
            }
            _ => {}
        }
    }
    None
}

/// Check if `stmt` is `expr - 1`, returning `expr`.
fn strip_minus_one(s: &str) -> Option<&str> {
    let cur = strip_outer_parens(s);
    let bytes = cur.as_bytes();
    let mut depth = 0i32;
    for i in 0..bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'-' if depth == 0 => {
                if (i > 0 && bytes[i - 1] == b'-')
                    || (i + 1 < bytes.len() && matches!(bytes[i + 1], b'-' | b'>'))
                {
                    continue;
                }
                let lhs = cur[..i].trim();
                let rhs = cur[i + 1..].trim();
                if rhs == "1" || rhs == "1U" || rhs == "1u" {
                    return Some(lhs);
                }
            }
            _ => {}
        }
    }
    None
}

fn count_ident_occurrences(haystack: &str, ident: &str) -> usize {
    let h: Vec<char> = haystack.chars().collect();
    let needle: Vec<char> = ident.chars().collect();
    if needle.is_empty() || needle.len() > h.len() {
        return 0;
    }
    let mut count = 0;
    let mut i = 0;
    while i + needle.len() <= h.len() {
        if h[i..i + needle.len()] == needle[..] {
            let left_ok = i == 0 || !is_ident_char(h[i - 1]);
            let right_ok = i + needle.len() == h.len() || !is_ident_char(h[i + needle.len()]);
            if left_ok && right_ok {
                count += 1;
                i += needle.len();
                continue;
            }
        }
        i += 1;
    }
    count
}

fn format_lval_for_inc(lval: &str) -> String {
    let trimmed = lval.trim();
    if trimmed.starts_with('*') {
        format!("({trimmed})")
    } else {
        trimmed.to_string()
    }
}

fn invert_cmp_op(op: &str) -> Option<&'static str> {
    match op {
        ">=" => Some("<"),
        ">" => Some("<="),
        "<=" => Some(">"),
        "<" => Some(">="),
        _ => None,
    }
}

fn indent_of(source: &[char], pos: usize) -> String {
    let mut line_start = pos;
    while line_start > 0 && source[line_start - 1] != '\n' {
        line_start -= 1;
    }
    let mut end = line_start;
    while end < pos && (source[end] == ' ' || source[end] == '\t') {
        end += 1;
    }
    st(&source[line_start..end])
}

/// Check if the `if` body performs a decrement of `lval` (possibly via `aliases`).
fn body_is_decrement_of(clean: &[char], body_open: usize, body_close: usize, lval: &str, aliases: &[String]) -> bool {
    let items = parse_block_items(clean, body_open + 1, body_close);
    if items.is_empty() || items.len() > 3 {
        return false;
    }
    let mut stmts = Vec::new();
    for it in &items {
        match *it {
            Item::Simple { start, end } => stmts.push(st(&clean[start..end - 1]).trim().to_string()),
            _ => return false,
        }
    }
    // Single statement: `L--`, `--L`, `L -= 1`, `L = L - 1`
    if stmts.len() == 1 {
        let s = stmts[0].as_str();
        if let Some(x) = s.strip_suffix("--") {
            return same_expr(x, lval);
        }
        if let Some(x) = s.strip_prefix("--") {
            return same_expr(x, lval);
        }
        if let Some((lhs, rhs)) = s.split_once("-=") {
            return same_expr(lhs, lval) && (rhs.trim() == "1" || rhs.trim() == "1U");
        }
        if let Some((lhs, rhs)) = split_assign(s) {
            if same_expr(lhs, lval) {
                if let Some(base) = strip_minus_one(strip_u8_mask(rhs)) {
                    return same_expr(base, lval) || aliases.iter().any(|a| same_expr(base, a));
                }
            }
        }
        return false;
    }
    // 2-3 statements:
    //   a = (a - 1) & 0xFF; lval = a;
    //   t3 = a - 1; lval = t3; v0 = t3 & 0xFF;
    let Some((d_lhs, d_rhs)) = split_assign(&stmts[0]) else {
        return false;
    };
    let Some(base) = strip_minus_one(strip_u8_mask(d_rhs)) else {
        return false;
    };
    if !(same_expr(base, lval) || aliases.iter().any(|a| same_expr(base, a))) {
        return false;
    }
    let Some((s_lhs, s_rhs)) = split_assign(&stmts[1]) else {
        return false;
    };
    if !same_expr(s_lhs, lval) || !same_expr(strip_u8_mask(s_rhs), d_lhs) {
        return false;
    }
    if stmts.len() == 3 {
        let Some((_, v_rhs)) = split_assign(&stmts[2]) else {
            return false;
        };
        if !same_expr(strip_u8_mask(v_rhs), d_lhs) {
            return false;
        }
    }
    true
}

/// Information about a matched increment-and-clamp sequence inside a block.
struct ClampSite {
    replace_start: usize,
    replace_end: usize,
    lval: String,
    op: String,
    bound: String,
    /// Optional following `if (expr == M) { body }` that tests the same counter.
    follow_if: Option<(usize, String, String)>, // (end_pos, const_M, inner_body)
}

fn find_sites_in_block(source: &[char], clean: &[char], from: usize, to: usize, out: &mut Vec<ClampSite>) {
    let items = parse_block_items(clean, from, to);

    // Recurse into nested `{ ... }` blocks first or after.
    for it in &items {
        if let Item::If { body_open, body_close, .. } = *it {
            find_sites_in_block(source, clean, body_open + 1, body_close, out);
        } else if let Item::Other { start, end } = *it {
            if let Some(open_rel) = clean[start..end].iter().position(|&c| c == '{') {
                let open = start + open_rel;
                if let Some(close) = matching_close(clean, open, '{', '}') {
                    find_sites_in_block(source, clean, open + 1, close, out);
                }
            }
        }
    }

    for i in 0..items.len() {
        let Item::If {
            start: if_start,
            cond_start,
            cond_end,
            body_open,
            body_close,
            has_else,
        } = items[i]
        else {
            continue;
        };
        if has_else {
            continue;
        }
        let cond_str = st(&clean[cond_start..cond_end]);
        let Some((cmp_lhs, cmp_op, cmp_rhs)) = split_compare(&cond_str) else {
            continue;
        };
        if !matches!(cmp_op, ">=" | ">") {
            continue;
        }

        // Case 1: Already `if (++L >= K) { L--; }` — look for a following `if (L == M) { ... }`.
        let cmp_lhs_clean = strip_u8_mask(cmp_lhs);
        if let Some(inner) = cmp_lhs_clean.strip_prefix("++") {
            let lval = strip_outer_parens(inner).to_string();
            if !lval.is_empty() && body_is_decrement_of(clean, body_open, body_close, &lval, &[]) {
                let follow = check_follow_if(source, clean, &items, i + 1, &lval, &[]);
                out.push(ClampSite {
                    replace_start: if_start,
                    replace_end: body_close + 1,
                    lval,
                    op: cmp_op.to_string(),
                    bound: cmp_rhs.to_string(),
                    follow_if: follow,
                });
            }
            continue;
        }

        // Case 2: Preceding increment run before `if (cond) { decrement }`.
        // Scan backwards up to 5 Simple items before `i`.
        let mut run_start = i;
        while run_start > 0 && i - run_start < 5 {
            if matches!(items[run_start - 1], Item::Simple { .. }) {
                run_start -= 1;
            } else {
                break;
            }
        }
        if run_start == i {
            continue;
        }

        // Try each suffix of [run_start..i] to find an increment of some lvalue `L`.
        let mut matched: Option<(usize, String, Vec<String>, Option<(usize, String, String)>)> = None;
        for s_idx in run_start..i {
            let slice = &items[s_idx..i];
            let mut stmts: Vec<String> = Vec::with_capacity(slice.len());
            for it in slice {
                if let Item::Simple { start, end } = *it {
                    stmts.push(st(&clean[start..end - 1]).trim().to_string());
                }
            }
            if let Some((lval, aliases, dead_decl)) = match_inc_run(&stmts) {
                // Check condition tests `lval` or one of `aliases`.
                let cond_ok = same_expr(cmp_lhs_clean, &lval)
                    || aliases.iter().any(|a| same_expr(cmp_lhs_clean, a));
                if !cond_ok {
                    continue;
                }
                if !body_is_decrement_of(clean, body_open, body_close, &lval, &aliases) {
                    continue;
                }
                let follow = check_follow_if(source, clean, &items, i + 1, &lval, &aliases);
                let live_after_pos = follow.as_ref().map_or(body_close + 1, |(end, _, _)| *end);
                let after_text = st(&clean[live_after_pos..to]);
                // Any eliminated temporary (dead_decl or alias) must not be referenced later.
                let mut alias_live = false;
                if let Some(ref decl_var) = dead_decl {
                    if count_ident_occurrences(&after_text, decl_var) > 0 {
                        alias_live = true;
                    }
                }
                for a in &aliases {
                    if !same_expr(a, &lval) && count_ident_occurrences(&after_text, a) > 0 {
                        alias_live = true;
                        break;
                    }
                }
                if alias_live {
                    continue;
                }
                matched = Some((items[s_idx].start(), lval, aliases, follow));
                break;
            }
        }

        if let Some((seq_start, lval, _aliases, follow)) = matched {
            out.push(ClampSite {
                replace_start: seq_start,
                replace_end: body_close + 1,
                lval,
                op: cmp_op.to_string(),
                bound: cmp_rhs.to_string(),
                follow_if: follow,
            });
        }
    }
}

/// Match an increment sequence on an lvalue `L`:
/// - `L++;` / `++L;` / `L += 1;` / `L = L + 1;`
/// - `[int t;] t = L; t += 1; [c = t;] L = c_or_t;`
/// - `t = L + 1; [c = t & 0xFF; [v = c;]] L = t;`
fn match_inc_run(stmts: &[String]) -> Option<(String, Vec<String>, Option<String>)> {
    if stmts.is_empty() {
        return None;
    }
    let mut idx = 0;
    let mut dead_decl: Option<String> = None;
    if let Some(var) = parse_simple_decl(&stmts[0]) {
        dead_decl = Some(var);
        idx = 1;
    }
    let rem = &stmts[idx..];
    if rem.is_empty() {
        return None;
    }

    // Single statement: `L++`, `++L`, `L += 1`, `L = L + 1`
    if rem.len() == 1 && dead_decl.is_none() {
        let s = rem[0].as_str();
        if let Some(x) = s.strip_suffix("++") {
            return Some((strip_outer_parens(x).to_string(), vec![], None));
        }
        if let Some(x) = s.strip_prefix("++") {
            return Some((strip_outer_parens(x).to_string(), vec![], None));
        }
        if let Some((lhs, rhs)) = s.split_once("+=") {
            if rhs.trim() == "1" || rhs.trim() == "1U" {
                return Some((strip_outer_parens(lhs).to_string(), vec![], None));
            }
        }
        if let Some((lhs, rhs)) = split_assign(s) {
            if let Some(base) = strip_plus_one(rhs) {
                if same_expr(lhs, base) {
                    return Some((strip_outer_parens(lhs).to_string(), vec![], None));
                }
            }
        }
        return None;
    }

    // Multi-statement temp-based increment:
    // Form A: `t = L; t += 1; [c = t;] L = c_or_t;`
    if rem.len() >= 3 && rem.len() <= 4 {
        if let Some((t_name, rhs0)) = split_assign(&rem[0]) {
            if is_ident(t_name) {
                let inc_ok = if let Some((a, b)) = rem[1].split_once("+=") {
                    same_expr(a, t_name) && (b.trim() == "1" || b.trim() == "1U")
                } else if let Some((a, b)) = split_assign(&rem[1]) {
                    same_expr(a, t_name) && strip_plus_one(b).is_some_and(|base| same_expr(base, t_name))
                } else {
                    false
                };
                if inc_ok {
                    let lval = rhs0.trim().to_string();
                    let mut aliases = vec![t_name.to_string()];
                    let mut cur_val = t_name.to_string();
                    let store_idx = if rem.len() == 4 {
                        if let Some((c_name, c_rhs)) = split_assign(&rem[2]) {
                            if is_ident(c_name) && same_expr(strip_u8_mask(c_rhs), &cur_val) {
                                aliases.push(c_name.to_string());
                                cur_val = c_name.to_string();
                                3
                            } else {
                                return None;
                            }
                        } else {
                            return None;
                        }
                    } else {
                        2
                    };
                    if let Some((s_lhs, s_rhs)) = split_assign(&rem[store_idx]) {
                        if same_expr(s_lhs, &lval) && same_expr(strip_u8_mask(s_rhs), &cur_val) {
                            return Some((lval, aliases, dead_decl));
                        }
                    }
                }
            }
        }
    }

    // Form B (m2c): `t = L + 1; [c = t & 0xFF; [v = c;]] L = t;`
    if rem.len() >= 2 && rem.len() <= 4 {
        if let Some((t_name, rhs0)) = split_assign(&rem[0]) {
            if is_ident(t_name) {
                if let Some(base) = strip_plus_one(rhs0) {
                    let lval = base.trim().to_string();
                    let mut aliases = vec![t_name.to_string()];
                    let mut last_alias = t_name.to_string();
                    let mut ok = true;
                    for mid in &rem[1..rem.len() - 1] {
                        if let Some((a_lhs, a_rhs)) = split_assign(mid) {
                            if is_ident(a_lhs) && same_expr(strip_u8_mask(a_rhs), &last_alias) {
                                aliases.push(a_lhs.to_string());
                                last_alias = a_lhs.to_string();
                            } else {
                                ok = false;
                                break;
                            }
                        } else {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        if let Some((s_lhs, s_rhs)) = split_assign(rem.last().unwrap()) {
                            if same_expr(s_lhs, &lval)
                                && aliases.iter().any(|a| same_expr(strip_u8_mask(s_rhs), a))
                            {
                                return Some((lval, aliases, dead_decl));
                            }
                        }
                    }
                }
            }
        }
    }

    None
}

fn check_follow_if(
    source: &[char],
    clean: &[char],
    items: &[Item],
    next_idx: usize,
    lval: &str,
    aliases: &[String],
) -> Option<(usize, String, String)> {
    let Item::If {
        cond_start,
        cond_end,
        body_open,
        body_close,
        has_else: false,
        ..
    } = *items.get(next_idx)?
    else {
        return None;
    };
    let cond_str = st(&clean[cond_start..cond_end]);
    let (lhs, op, rhs) = split_compare(&cond_str)?;
    if op != "==" {
        return None;
    }
    let lhs_clean = strip_u8_mask(lhs);
    if same_expr(lhs_clean, lval) || aliases.iter().any(|a| same_expr(lhs_clean, a)) {
        let body = st(&source[body_open + 1..body_close]);
        return Some((body_close + 1, rhs.trim().to_string(), body));
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end.saturating_sub(1));

    let mut sites = Vec::new();
    find_sites_in_block(source, clean, from, to, &mut sites);
    if sites.is_empty() {
        return vec![];
    }

    let mut out: Vec<(Text, Text)> = Vec::new();
    let mut push = |cand: Text| {
        if cand != source && out.len() < LIMIT && !out.iter().any(|(_, t)| *t == cand) {
            out.push((cs(FAMILY), cand));
        }
    };

    for site in sites {
        let ind = indent_of(source, site.replace_start);
        let inc_lval = format_lval_for_inc(&site.lval);
        let plain_if = format!(
            "if (++{inc_lval} {} {}) {{\n{ind}    {inc_lval}--;\n{ind}}}",
            site.op, site.bound
        );
        let inv_if = invert_cmp_op(&site.op).map(|inv| {
            format!(
                "if (++{inc_lval} {inv} {}) {{\n{ind}}} else {{\n{ind}    {inc_lval}--;\n{ind}}}",
                site.bound
            )
        });

        if let Some((follow_end, ref m_const, ref body)) = site.follow_if {
            let trimmed_body = body.trim();
            // 1. Fold + plain follow `if (L == M)`
            let rep_plain = format!(
                "{plain_if}\n{ind}if ({} == {m_const}) {{\n{ind}    {trimmed_body}\n{ind}}}",
                site.lval
            );
            push(edit(source, &[(site.replace_start, follow_end, cs(&rep_plain))]));

            // 2. Fold + single-case `switch (L) { case M: ... break; }`
            let rep_switch = format!(
                "{plain_if}\n{ind}switch ({}) {{\n{ind}    case {m_const}:\n{ind}        {trimmed_body}\n{ind}        break;\n{ind}}}",
                site.lval
            );
            push(edit(source, &[(site.replace_start, follow_end, cs(&rep_switch))]));

            // 3. Empty-then `if (++L < K) {} else { L--; }` + plain follow `if (L == M)`
            if let Some(ref inv) = inv_if {
                let rep_inv = format!(
                    "{inv}\n{ind}if ({} == {m_const}) {{\n{ind}    {trimmed_body}\n{ind}}}",
                    site.lval
                );
                push(edit(source, &[(site.replace_start, follow_end, cs(&rep_inv))]));
            }
        } else {
            // No follow `if == M`: emit plain fold and empty-then `else` form.
            push(edit(source, &[(site.replace_start, site.replace_end, cs(&plain_if))]));
            if let Some(ref inv) = inv_if {
                push(edit(source, &[(site.replace_start, site.replace_end, cs(inv))]));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "preinc_clamp_condition.variants" => {
            Some(list(&variants(&text_of(a[0]), &text_of(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Text {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Saved best shape from Aero Fighters Assault `func_8029DDD8` (score 152 -> 0 under IDO 7.1 -O2).
    const SEED_SAVED_BEST: &str = "s32 func_8029DDD8(u8 *arg0) {
    s32 sp34;
    s32 temp_a0;

    if (*(u8 *)(arg0 + 0xB4) == 2) {
        *(u8 *)(arg0 + 0xB6) = *(u8 *)((s8 *)&D_80348B50 + 0x48);
        if (D_8032AA80 == 1) {
            int temp;
            temp = *(u8 *)((s8 *)&D_80348B50 + 0x66);
            temp += 1;
            temp_a0 = temp;
            *(u8 *)((s8 *)&D_80348B50 + 0x66) = temp_a0;
            if (((*(u8 *)((s8 *)&D_80348B50 + 0x66)) & 0xFF) >= 4) {
                temp_a0 = (temp_a0 - 1) & 0xFF;
                *(u8 *)((s8 *)&D_80348B50 + 0x66) = temp_a0;
            }
            if ((temp_a0 & 0xFF) == 3) {
                *(u8 *)((s8 *)&D_80348B50 + 0x5C) = *(u8 *)((s8 *)&D_80348B50 + 0x5C) | 0x10;
            }
        }
    }
    return 1;
}
";

    fn texts(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(f, t)| {
                assert_eq!(st(&f), FAMILY);
                st(&t)
            })
            .collect()
    }

    #[test]
    fn folds_spilled_byte_increment_clamp_with_switch_and_else_variants() {
        let out = texts(SEED_SAVED_BEST, "func_8029DDD8");
        assert!(
            out.iter().any(|t| !t.contains("int temp;")
                && t.contains("if (++(*(u8 *)((s8 *)&D_80348B50 + 0x66)) >= 4)")
                && t.contains("(*(u8 *)((s8 *)&D_80348B50 + 0x66))--;")
                && t.contains("switch (*(u8 *)((s8 *)&D_80348B50 + 0x66))")
                && t.contains("case 3:")),
            "expected preinc + switch child, got:\n{out:#?}"
        );
        assert!(
            out.iter().any(|t| !t.contains("int temp;")
                && t.contains("if (++(*(u8 *)((s8 *)&D_80348B50 + 0x66)) < 4)")
                && t.contains("else {")
                && t.contains("(*(u8 *)((s8 *)&D_80348B50 + 0x66))--;")),
            "expected empty-then else child, got:\n{out:#?}"
        );
    }

    #[test]
    fn folds_plain_postinc_and_struct_field() {
        let src = "void f(S *p) {
    p->cnt++;
    if (p->cnt >= 4) {
        p->cnt--;
    }
    if (p->cnt == 3) {
        p->flags |= 0x10;
    }
}
";
        let out = texts(src, "f");
        assert!(out.iter().any(|t| t.contains("if (++p->cnt >= 4)") && t.contains("switch (p->cnt)")));
        assert!(out.iter().any(|t| t.contains("if (++p->cnt < 4)") && t.contains("else {")));
    }

    #[test]
    fn skips_when_inner_temp_is_used_later() {
        let src = "s32 f(u8 *p) {
    int temp;
    temp = *p;
    temp += 1;
    *p = temp;
    if (*p >= 4) {
        *p = (*p - 1) & 0xFF;
    }
    return temp;
}
";
        assert!(texts(src, "f").is_empty());
    }
}
