//! Rust-only repair: split a 32-bit bitwise-OR assignment whose constant has both non-zero low 16 bits and non-zero
//! high 16 bits into two separate `|=` statements (low 16 bits and high 16 bits).
//!
//! Hypothesis (gcc-2.7.2-kmc -O2 -g, measured on `func_80121B00`, 1350 -> 0): when the C source writes
//! `lhs |= 0x00200040;` (or `lhs = lhs | 0x00200040;` / `lhs = (T)(lhs | 0x00200040);`), GCC builds the full 32-bit
//! constant (`lui $tmp, 0x20; ori $tmp, $tmp, 0x40; or $reg, $reg, $tmp`). Splitting into `lhs |= 0x40;` followed by
//! `lhs |= 0x200000;` lets GCC emit `ori $reg, $reg, 0x40` and `lui $hi, 0x20; or $reg, $reg, $hi`, and when multiple
//! sites in the function share the high 16-bit constant, GCC can reuse `$hi` (e.g. `$s2`) across blocks.
//!
//! Children:
//! - When there are multiple matching sites, splitting all sites simultaneously (LOW then HIGH) is emitted first,
//!   followed by each site individually (LOW then HIGH), any proper subset of >= 2 sites sharing the same high 16-bit
//!   constant (LOW then HIGH), then the reverse order (HIGH then LOW) for all sites and each site individually.
use super::aero_text::{text, trim_span};
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "bit_or_low_high_split",
    families: &["bit_or_low_high_split"],
    needs: &["source", "name"],
    order: 115,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "bit_or_low_high_split";
const MAX_CHILDREN: usize = 24;

struct Site {
    start: usize,
    end: usize,
    indent: String,
    lhs: String,
    low: u32,
    high: u32,
    unbraced: bool,
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_c_keyword(s: &str) -> bool {
    matches!(
        s,
        "return"
            | "if"
            | "else"
            | "while"
            | "for"
            | "switch"
            | "case"
            | "default"
            | "goto"
            | "do"
            | "break"
            | "continue"
            | "sizeof"
            | "typedef"
            | "struct"
            | "union"
            | "enum"
            | "static"
            | "extern"
            | "const"
            | "volatile"
            | "register"
            | "void"
            | "char"
            | "short"
            | "int"
            | "long"
            | "signed"
            | "unsigned"
            | "float"
            | "double"
            | "s8"
            | "u8"
            | "s16"
            | "u16"
            | "s32"
            | "u32"
            | "s64"
            | "u64"
            | "f32"
            | "f64"
    )
}

fn is_int_type_name(s: &str) -> bool {
    let words: Vec<&str> = s.split_whitespace().collect();
    if words.is_empty() {
        return false;
    }
    words.iter().all(|w| {
        matches!(
            *w,
            "s8" | "u8"
                | "s16"
                | "u16"
                | "s32"
                | "u32"
                | "s64"
                | "u64"
                | "char"
                | "short"
                | "int"
                | "long"
                | "signed"
                | "unsigned"
                | "const"
        )
    })
}

/// Strip outer balanced parentheses and optional leading C integer casts like `(u32)` or `(unsigned int)`.
fn strip_parens_and_casts(mut s: &str) -> &str {
    loop {
        s = s.trim();
        if !s.starts_with('(') {
            return s;
        }
        let bytes = s.as_bytes();
        let mut depth = 0i32;
        let mut close = None;
        for (i, &b) in bytes.iter().enumerate() {
            match b {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(c) = close else { return s };
        if c + 1 == s.len() {
            s = &s[1..c];
            continue;
        }
        let inside = s[1..c].trim();
        if is_int_type_name(inside) {
            s = &s[c + 1..];
            continue;
        }
        return s;
    }
}

/// Parse a single C integer literal (hex or decimal, optional sign, optional U/L suffixes) as a u32.
fn parse_int_literal(raw: &str) -> Option<u32> {
    let s = strip_parens_and_casts(raw).trim();
    if s.is_empty() {
        return None;
    }
    let (neg, rest) = if let Some(r) = s.strip_prefix('-') {
        (true, r.trim())
    } else if let Some(r) = s.strip_prefix('+') {
        (false, r.trim())
    } else {
        (false, s)
    };
    let core = rest.trim_end_matches(|c: char| matches!(c, 'u' | 'U' | 'l' | 'L'));
    if core.is_empty() {
        return None;
    }
    let val: i128 = if let Some(hex) = core.strip_prefix("0x").or_else(|| core.strip_prefix("0X")) {
        if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        i128::from_str_radix(hex, 16).ok()?
    } else if core.chars().all(|c| c.is_ascii_digit()) {
        if core.len() > 1 && core.starts_with('0') {
            i128::from_str_radix(core, 8).ok()?
        } else {
            core.parse::<i128>().ok()?
        }
    } else {
        return None;
    };
    let signed = if neg { -val } else { val };
    if signed < i32::MIN as i128 || signed > u32::MAX as i128 {
        return None;
    }
    Some(signed as u32)
}

/// Split `s` on top-level single `|` operators (not `||` or `|=`).
fn split_top_or(s: &str) -> Option<Vec<&str>> {
    let bytes = s.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            b'|' if depth == 0 => {
                let prev = if i > 0 { bytes[i - 1] } else { 0 };
                let next = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
                if prev == b'|' || next == b'|' || next == b'=' {
                    return None;
                }
                parts.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 {
        return None;
    }
    parts.push(s[start..].trim());
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    Some(parts)
}

/// Recursively flatten top-level `|` chains (unwrapping outer parens and integer casts).
fn flatten_or_terms<'a>(s: &'a str, out: &mut Vec<&'a str>) -> bool {
    let inner = strip_parens_and_casts(s);
    let Some(parts) = split_top_or(inner) else { return false };
    if parts.len() == 1 {
        out.push(inner);
        return true;
    }
    for p in parts {
        if !flatten_or_terms(p, out) {
            return false;
        }
    }
    true
}

/// Evaluate an expression composed solely of integer literals combined with `|`.
fn eval_or_const(s: &str) -> Option<u32> {
    let mut terms = Vec::new();
    if !flatten_or_terms(s, &mut terms) || terms.is_empty() {
        return None;
    }
    let mut acc = 0u32;
    for t in terms {
        acc |= parse_int_literal(t)?;
    }
    Some(acc)
}

/// Check that `lhs` is a side-effect-free, non-volatile lvalue (not a declaration or function call).
fn is_safe_lvalue(lhs: &str) -> bool {
    let lhs = lhs.trim();
    if lhs.is_empty() {
        return false;
    }
    if lhs.contains("++")
        || lhs.contains("--")
        || lhs.contains('=')
        || lhs.contains(';')
        || lhs.contains('{')
        || lhs.contains('}')
        || lhs.contains('?')
        || lhs.contains(':')
        || lhs.contains("&&")
        || lhs.contains("||")
        || lhs.contains("volatile")
    {
        return false;
    }
    // Reject declarations like `s32 x` (plain words with whitespace and no operators).
    if !lhs.contains('*') && !lhs.contains("->") && !lhs.contains('.') && !lhs.contains('[') && !lhs.contains('(') {
        let mut chars = lhs.chars();
        let Some(first) = chars.next() else { return false };
        if !(first.is_ascii_alphabetic() || first == '_') {
            return false;
        }
        return chars.all(is_ident_char) && !is_c_keyword(lhs);
    }
    // Reject function calls inside the lvalue, except M2C_FIELD(...).
    let chars: Vec<char> = lhs.chars().collect();
    for i in 0..chars.len() {
        if chars[i] == '(' {
            let mut j = i;
            while j > 0 && chars[j - 1].is_whitespace() {
                j -= 1;
            }
            if j > 0 && is_ident_char(chars[j - 1]) {
                let mut k = j;
                while k > 0 && is_ident_char(chars[k - 1]) {
                    k -= 1;
                }
                let word: String = chars[k..j].iter().collect();
                if word != "M2C_FIELD" {
                    return false;
                }
            }
        }
    }
    true
}

/// Parse `lhs |= K` or `lhs = (T)(lhs | K)` (including `lhs = lhs | K1 | K2`).
fn parse_or_stmt(stmt: &str) -> Option<(String, u32, u32)> {
    let chars: Vec<char> = stmt.chars().collect();
    let mut depth = 0i32;
    let mut op: Option<(usize, usize, bool)> = None; // (start, end, is_or_assign)
    let mut i = 0usize;
    while i < chars.len() {
        match chars[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            ',' if depth == 0 => return None,
            '|' if depth == 0 && i + 1 < chars.len() && chars[i + 1] == '=' => {
                if op.is_some() {
                    return None;
                }
                op = Some((i, i + 2, true));
                i += 2;
                continue;
            }
            '=' if depth == 0 => {
                let prev = if i > 0 { chars[i - 1] } else { ' ' };
                let next = if i + 1 < chars.len() { chars[i + 1] } else { ' ' };
                if next == '=' || matches!(prev, '=' | '!' | '<' | '>' | '+' | '-' | '*' | '/' | '%' | '&' | '^' | '|') {
                    i += 1;
                    continue;
                }
                if op.is_some() {
                    return None;
                }
                op = Some((i, i + 1, false));
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 {
        return None;
    }
    let (op_start, op_end, is_or_assign) = op?;
    let lhs: String = chars[..op_start].iter().collect();
    let rhs: String = chars[op_end..].iter().collect();
    let (lhs, rhs) = (lhs.trim(), rhs.trim());
    if !is_safe_lvalue(lhs) || rhs.is_empty() {
        return None;
    }
    let k = if is_or_assign {
        eval_or_const(rhs)?
    } else {
        let mut terms = Vec::new();
        if !flatten_or_terms(rhs, &mut terms) || terms.len() < 2 {
            return None;
        }
        let lhs_norm = squash(strip_parens_and_casts(lhs));
        let mut acc = 0u32;
        let mut saw_const = false;
        let mut saw_lhs = false;
        for t in terms {
            if let Some(v) = parse_int_literal(t) {
                acc |= v;
                saw_const = true;
            } else if !saw_lhs && squash(strip_parens_and_casts(t)) == lhs_norm {
                saw_lhs = true;
            } else {
                return None;
            }
        }
        if !saw_const || !saw_lhs {
            return None;
        }
        acc
    };
    let low = k & 0xFFFF;
    let high = k & 0xFFFF_0000;
    if low == 0 || high == 0 {
        return None;
    }
    Some((lhs.to_string(), low, high))
}

/// If a statement begins with an unbraced `if (...)` or `else`, advance past it and mark `unbraced = true`.
fn unwrap_unbraced_control(clean: &[char], mut start: usize, end: usize) -> (usize, bool) {
    let mut unbraced = false;
    loop {
        let (a, b) = trim_span(clean, start, end);
        if a >= b {
            return (start, unbraced);
        }
        let s = text(clean, a, b);
        if s.starts_with("else") && s.get(4..5).is_some_and(|c| !is_ident_char(c.chars().next().unwrap())) {
            start = a + 4;
            unbraced = true;
            continue;
        }
        if s.starts_with("if") && s.get(2..3).is_some_and(|c| !is_ident_char(c.chars().next().unwrap())) {
            let mut j = a + 2;
            while j < b && clean[j].is_whitespace() {
                j += 1;
            }
            if j < b && clean[j] == '(' {
                let mut depth = 0i32;
                let mut close = None;
                for k in j..b {
                    match clean[k] {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                close = Some(k);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(c) = close {
                    start = c + 1;
                    unbraced = true;
                    continue;
                }
            }
        }
        return (a, unbraced);
    }
}

fn line_indent(source: &[char], pos: usize) -> String {
    let mut line_start = pos;
    while line_start > 0 && source[line_start - 1] != '\n' {
        line_start -= 1;
    }
    let mut end = line_start;
    while end < pos && (source[end] == ' ' || source[end] == '\t') {
        end += 1;
    }
    source[line_start..end].iter().collect()
}

fn find_sites(source: &[char], clean: &[char], body_start: usize, body_end: usize) -> Vec<Site> {
    let mut sites = Vec::new();
    let mut depth = 0i32;
    let mut stmt_start = body_start;
    let mut i = body_start;
    while i < body_end {
        match clean[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            '{' | '}' | ':' if depth == 0 => {
                stmt_start = i + 1;
            }
            ';' if depth == 0 => {
                let (s_start, unbraced) = unwrap_unbraced_control(clean, stmt_start, i);
                let (a, b) = trim_span(clean, s_start, i);
                if a < b {
                    let stmt = text(clean, a, b);
                    if let Some((lhs, low, high)) = parse_or_stmt(&stmt) {
                        // Use original source slice for lhs formatting if comments weren't inside.
                        let indent = line_indent(source, a);
                        sites.push(Site {
                            start: a,
                            end: i + 1,
                            indent,
                            lhs,
                            low,
                            high,
                            unbraced,
                        });
                    }
                }
                stmt_start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    sites
}

fn render_site(site: &Site, low_first: bool) -> Vec<char> {
    let (first, second) = if low_first {
        (site.low, site.high)
    } else {
        (site.high, site.low)
    };
    let s = if site.unbraced {
        format!("{{ {} |= 0x{first:X}; {} |= 0x{second:X}; }}", site.lhs, site.lhs)
    } else {
        format!("{} |= 0x{first:X};\n{}{} |= 0x{second:X};", site.lhs, site.indent, site.lhs)
    };
    cs(&s)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    if part.opening + 1 >= part.end {
        return vec![];
    }
    let sites = find_sites(source, &part.clean, part.opening + 1, part.end - 1);
    if sites.is_empty() {
        return vec![];
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: BTreeSet<Vec<char>> = BTreeSet::new();
    let mut push_plan = |indices: &[usize], low_first: bool| {
        if out.len() >= MAX_CHILDREN || indices.is_empty() {
            return;
        }
        let edits: Vec<(usize, usize, Vec<char>)> = indices
            .iter()
            .map(|&idx| {
                let s = &sites[idx];
                (s.start, s.end, render_site(s, low_first))
            })
            .collect();
        let candidate = edit(source, &edits);
        if candidate != source && seen.insert(candidate.clone()) {
            out.push((cs(FAMILY), candidate));
        }
    };

    let all: Vec<usize> = (0..sites.len()).collect();

    // 1. All sites simultaneously (LOW then HIGH) when multiple sites exist.
    if sites.len() >= 2 {
        push_plan(&all, true);
    }

    // 2. Proper subsets of >= 2 sites sharing the same high 16-bit constant (LOW then HIGH).
    if sites.len() >= 3 {
        let mut by_high: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (i, s) in sites.iter().enumerate() {
            by_high.entry(s.high).or_default().push(i);
        }
        for group in by_high.values() {
            if group.len() >= 2 && group.len() < sites.len() {
                push_plan(group, true);
            }
        }
    }

    // 3. Individual sites (LOW then HIGH).
    for i in 0..sites.len() {
        push_plan(&[i], true);
    }

    // 4. Reverse order (HIGH then LOW): all sites, then individual sites.
    if sites.len() >= 2 {
        push_plan(&all, false);
    }
    for i in 0..sites.len() {
        push_plan(&[i], false);
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "bit_or_low_high_split.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(fam, text)| {
                assert_eq!(fam, cs(FAMILY));
                text.into_iter().collect()
            })
            .collect()
    }

    #[test]
    fn splits_two_sites_simultaneously_func_80121b00_shape() {
        let src = "\
void func_80121B00(s32 *arg0, s32 arg1) {
    u32 flags;
    flags = *arg0;
    if (arg1 != 0) {
        flags |= 0x00200040;
    } else {
        flags = (u32)(flags | 0x00200080);
    }
    *arg0 = flags;
}
";
        let out = run(src, "func_80121B00");
        assert!(!out.is_empty());
        // First child splits both sites simultaneously (LOW then HIGH).
        let want_both = "\
void func_80121B00(s32 *arg0, s32 arg1) {
    u32 flags;
    flags = *arg0;
    if (arg1 != 0) {
        flags |= 0x40;
        flags |= 0x200000;
    } else {
        flags |= 0x80;
        flags |= 0x200000;
    }
    *arg0 = flags;
}
";
        assert_eq!(out[0], want_both);
        // Individual sites and reverse order are also offered.
        assert!(out.iter().any(|c| c.contains("flags |= 0x40;\n        flags |= 0x200000;") && c.contains("flags = (u32)(flags | 0x00200080);")));
        assert!(out.iter().any(|c| c.contains("flags |= 0x200000;\n        flags |= 0x40;") && c.contains("flags |= 0x200000;\n        flags |= 0x80;")));
    }

    #[test]
    fn splits_or_chain_and_pointer_lvalue() {
        let src = "\
void f(u32 *p) {
    *p = *p | 0x10 | 0x80000000U;
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0],
            "\
void f(u32 *p) {
    *p |= 0x10;
    *p |= 0x80000000;
}
"
        );
        assert_eq!(
            out[1],
            "\
void f(u32 *p) {
    *p |= 0x80000000;
    *p |= 0x10;
}
"
        );
    }

    #[test]
    fn wraps_unbraced_if_statement() {
        let src = "\
void f(u32 x, s32 c) {
    if (c)
        x |= 0x10002;
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("{ x |= 0x2; x |= 0x10000; }"), "{}", out[0]);
    }

    #[test]
    fn ignores_low_only_high_only_and_impure_lvalues() {
        let src = "\
void f(u32 x, u32 *p, volatile u32 *v) {
    x |= 0xFFFF;
    x |= 0x10000;
    x = x | 0;
    *p++ |= 0x10001;
    *(volatile u32 *)v |= 0x10001;
    get_ptr()->flags |= 0x10001;
}
";
        assert!(run(src, "f").is_empty());
    }
}
