//! Rust-only repair: recover an IDO `-O2` by-value 8-byte (2-word) struct copy
//! where uopt forwarded one word's value directly into the destination store while
//! reloading the other word from the source struct.
//!
//! Under IDO 5.3 / 7.1 `-O2`, assigning fields of an 8-byte struct `S` and then
//! copying `S` by value into `D`:
//! ```c
//! gCallbackEntryA.fn = func_80203FC4;
//! gCallbackEntryA.ctx = 0;
//! gAudioEventCallbackTable[0].entries[gAudioEventCallbackTable[0].count] = gCallbackEntryA;
//! ```
//! forwards `func_80203FC4` directly into word 0 of the destination while reloading
//! word 1 from `gCallbackEntryA + 4`. Both `m2c` (via `M2C_FIELD` / raw `char *`
//! casts) and field-by-field rewrites split the copy into two stores:
//! ```c
//! dst.fn = func_80203FC4;
//! dst.ctx = gCallbackEntryA.ctx;
//! ```
//! Re-compiling the split field stores causes IDO to fold the reloaded `0` and
//! compute the indexed destination address twice (`3635` vs `55` under `ido-7.1 -O2`,
//! and `3635 -> 0` under `ido-5.3 -O2` on `initAudioEventCallbacks` / `func_80203930`
//! in `aero-fighters-assaul`). Rewriting the pair back into a single struct
//! assignment restores the exact single-address, word-1-reloading copy.
use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::{HashMap, HashSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_forwarded_struct_copy",
    families: &["ido_forwarded_struct_copy"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_forwarded_struct_copy";
const TYPEDEF_NAME: &str = "__repair_pair_copy";
const TYPEDEF_DECL: &str = "typedef struct { s32 w0; s32 w1; } __repair_pair_copy;\n";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0i32;
        let mut wraps = true;
        for (idx, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && idx + 1 < t.len() {
                        wraps = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps && depth == 0 {
            s = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

fn strip_leading_casts(mut s: &str) -> &str {
    loop {
        let t = strip_outer_parens(s);
        if !t.starts_with('(') {
            return t;
        }
        let mut depth = 0i32;
        let mut close_idx = None;
        for (idx, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close_idx = Some(idx);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(close) = close_idx else {
            return t;
        };
        let inside = t[1..close].trim();
        let after = t[close + 1..].trim();
        if after.is_empty() || inside.is_empty() {
            return t;
        }
        // Heuristic for a C type cast like `(s32)`, `(void *)`, `(s32 *)`:
        let looks_like_type = inside.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '_' | '*' | ' ' | '\t')
        }) && !inside.contains("==")
            && !inside.starts_with("0x")
            && !inside.chars().next().unwrap().is_ascii_digit();
        if looks_like_type {
            s = after;
        } else {
            return t;
        }
    }
}

fn parse_int(s: &str) -> Option<i64> {
    let s = strip_outer_parens(s.trim());
    if let Some(neg) = s.strip_prefix('-') {
        parse_int(neg).map(|v| -v)
    } else if let Some(pos) = s.strip_prefix('+') {
        parse_int(pos)
    } else if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        let hex = hex.trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
        i64::from_str_radix(hex, 16).ok()
    } else {
        let dec = s.trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
        dec.parse::<i64>().ok()
    }
}

fn norm_val(s: &str) -> String {
    let t = strip_leading_casts(s);
    // Normalize `&func_foo` vs `func_foo` for function-pointer comparisons.
    let t = t.strip_prefix('&').map(|r| r.trim()).unwrap_or(t);
    t.chars().filter(|c| !c.is_whitespace()).collect()
}

fn norm_expr(s: &str) -> String {
    strip_outer_parens(s)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

/// Split a top-level `lhs = rhs;` assignment (ignoring `==`, `!=`, `<=`, `>=`, `+=`, etc.).
fn split_plain_assign(stmt: &str) -> Option<(&str, &str)> {
    let s = stmt.trim().strip_suffix(';')?.trim();
    let bytes = s.as_bytes();
    let mut paren = 0i32;
    let mut bracket = 0i32;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' => paren += 1,
            b')' => paren -= 1,
            b'[' => bracket += 1,
            b']' => bracket -= 1,
            b'=' if paren == 0 && bracket == 0 => {
                let prev = i.checked_sub(1).and_then(|k| bytes.get(k)).copied();
                let next = bytes.get(i + 1).copied();
                if matches!(
                    prev,
                    Some(b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^')
                ) || next == Some(b'=')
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct MemberAccess {
    base: String,
    is_arrow: bool,
    field: String,
}

/// Parse `base.field` or `base->field` at the outermost level.
fn parse_member_access(expr: &str) -> Option<MemberAccess> {
    let s = strip_leading_casts(expr);
    let bytes = s.as_bytes();
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut last_dot: Option<(usize, bool)> = None;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => paren += 1,
            b')' => paren -= 1,
            b'[' => bracket += 1,
            b']' => bracket -= 1,
            b'.' if paren == 0 && bracket == 0 => {
                last_dot = Some((i, false));
            }
            b'-' if paren == 0 && bracket == 0 && bytes.get(i + 1) == Some(&b'>') => {
                last_dot = Some((i, true));
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    let (pos, is_arrow) = last_dot?;
    let base = s[..pos].trim();
    let field = s[pos + if is_arrow { 2 } else { 1 }..].trim();
    if base.is_empty() || !is_ident(field) {
        return None;
    }
    Some(MemberAccess {
        base: base.to_string(),
        is_arrow,
        field: field.to_string(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OffsetAccess {
    base: String,
    offset: i64,
}

/// Parse `M2C_FIELD(base, T *, off)` or `*((T *) (((char *) (base)) + off))`.
fn parse_offset_access(expr: &str) -> Option<OffsetAccess> {
    let s = strip_leading_casts(expr);
    // 1. M2C_FIELD(base, type, off)
    if let Some(rest) = s.strip_prefix("M2C_FIELD") {
        let rest = rest.trim();
        if rest.starts_with('(') && rest.ends_with(')') {
            let inner = &rest[1..rest.len() - 1];
            let args = split_top_level_commas(inner);
            if args.len() == 3 {
                let off = parse_int(args[2])?;
                return Some(OffsetAccess {
                    base: strip_outer_parens(args[0]).to_string(),
                    offset: off,
                });
            }
        }
    }
    // 2. *((T *) (((char *) base) + off)) or *(T *)(base + off)
    if let Some(deref) = s.strip_prefix('*') {
        let ptr = strip_leading_casts(deref);
        let (lhs, off) = split_trailing_offset(ptr)?;
        let base = strip_leading_casts(lhs);
        if !base.is_empty() {
            return Some(OffsetAccess {
                base: base.to_string(),
                offset: off,
            });
        }
    }
    None
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut start = 0usize;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            ',' if paren == 0 && bracket == 0 => {
                parts.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(s[start..].trim());
    parts
}

/// Split `expr + off` or `expr - off` at the outermost additive operator; returns `(expr, off)`.
fn split_trailing_offset(expr: &str) -> Option<(&str, i64)> {
    let s = strip_outer_parens(expr);
    let bytes = s.as_bytes();
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut last_op: Option<(usize, i64)> = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' => paren += 1,
            b')' => paren -= 1,
            b'[' => bracket += 1,
            b']' => bracket -= 1,
            b'+' if paren == 0 && bracket == 0 && i > 0 => {
                last_op = Some((i, 1));
            }
            b'-' if paren == 0 && bracket == 0 && i > 0 && bytes.get(i + 1) != Some(&b'>') => {
                last_op = Some((i, -1));
            }
            _ => {}
        }
    }
    let (pos, sign) = last_op?;
    let lhs = s[..pos].trim();
    let rhs = s[pos + 1..].trim();
    let val = parse_int(rhs)?;
    Some((lhs, sign * val))
}

#[derive(Clone, Debug)]
struct StmtLine {
    /// Byte range of this line (from line start through trailing `\n` or end) inside `body`.
    start: usize,
    end: usize,
    indent: String,
    text: String,
}

fn collect_statement_lines(body: &str) -> Vec<StmtLine> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    for raw in body.split_inclusive('\n') {
        let trimmed = raw.trim();
        let indent_len = raw.len() - raw.trim_start_matches([' ', '\t']).len();
        let indent = raw[..indent_len].to_string();
        if !trimmed.is_empty() {
            out.push(StmtLine {
                start: pos,
                end: pos + raw.len(),
                indent,
                text: trimmed.to_string(),
            });
        }
        pos += raw.len();
    }
    out
}

#[derive(Clone, Debug)]
struct Replacement {
    /// Byte span in `body` covering the two consecutive store lines.
    start: usize,
    end: usize,
    replacement: String,
    needs_typedef: bool,
}

fn find_replacements(body: &str) -> Vec<Replacement> {
    let lines = collect_statement_lines(body);
    // Track last assigned normalized value for:
    // - member accesses: (norm_base, field) -> norm_val
    // - offset accesses: (norm_base, offset) -> norm_val
    let mut member_vals: HashMap<(String, String), String> = HashMap::new();
    let mut offset_vals: HashMap<(String, i64), String> = HashMap::new();

    let mut replacements = Vec::new();
    let mut idx = 0usize;
    while idx < lines.len() {
        let cur = &lines[idx];
        let mut matched_pair = false;

        if idx + 1 < lines.len() {
            let nxt = &lines[idx + 1];
            // Both lines must be adjacent statements in the same block (no `{` or `}` between them).
            let between = &body[cur.end..nxt.start];
            let same_block = !between.contains('{') && !between.contains('}');
            if same_block {
                if let (Some((lhs0, rhs0)), Some((lhs1, rhs1))) =
                    (split_plain_assign(&cur.text), split_plain_assign(&nxt.text))
                {
                    // Case 1: Typed member-access pair (`dst.f0 = V; dst.f1 = src.f1;` or reversed)
                    if let (Some(d0), Some(d1)) =
                        (parse_member_access(lhs0), parse_member_access(lhs1))
                    {
                        if norm_expr(&d0.base) == norm_expr(&d1.base)
                            && d0.is_arrow == d1.is_arrow
                            && d0.field != d1.field
                        {
                            // Subcase 1a: word 0 forwarded, word 1 reloaded from src
                            let candidate_src = if let Some(s1) = parse_member_access(rhs1) {
                                if s1.field == d1.field
                                    && norm_expr(&s1.base) != norm_expr(&d0.base)
                                    && member_vals
                                        .get(&(norm_expr(&s1.base), d0.field.clone()))
                                        .is_some_and(|v| v == &norm_val(rhs0))
                                {
                                    Some(s1)
                                } else {
                                    None
                                }
                            } else {
                                None
                            };
                            // Subcase 1b: word 0 reloaded from src, word 1 forwarded
                            let candidate_src = candidate_src.or_else(|| {
                                let s0 = parse_member_access(rhs0)?;
                                if s0.field == d0.field
                                    && norm_expr(&s0.base) != norm_expr(&d0.base)
                                    && member_vals
                                        .get(&(norm_expr(&s0.base), d1.field.clone()))
                                        .is_some_and(|v| v == &norm_val(rhs1))
                                {
                                    Some(s0)
                                } else {
                                    None
                                }
                            });

                            if let Some(src) = candidate_src {
                                let dst_expr = if d0.is_arrow {
                                    format!("*({})", d0.base)
                                } else {
                                    d0.base.clone()
                                };
                                let src_expr = if src.is_arrow {
                                    format!("*({})", src.base)
                                } else {
                                    src.base.clone()
                                };
                                replacements.push(Replacement {
                                    start: cur.start,
                                    end: nxt.end,
                                    replacement: format!("{}{dst_expr} = {src_expr};\n", cur.indent),
                                    needs_typedef: false,
                                });
                                matched_pair = true;
                            }
                        }
                    }

                    // Case 2: Raw offset / M2C_FIELD pair
                    if !matched_pair {
                        if let (Some(d0), Some(d1)) =
                            (parse_offset_access(lhs0), parse_offset_access(lhs1))
                        {
                            if norm_expr(&d0.base) == norm_expr(&d1.base)
                                && d1.offset == d0.offset + 4
                            {
                                // Subcase 2a: word 0 forwarded, word 1 reloaded from src + 4
                                let candidate_src = if let Some(s1) = parse_offset_access(rhs1) {
                                    if s1.offset == 4
                                        && norm_expr(&s1.base) != norm_expr(&d0.base)
                                        && offset_vals
                                            .get(&(norm_expr(&s1.base), 0))
                                            .is_some_and(|v| v == &norm_val(rhs0))
                                    {
                                        Some(s1.base)
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                };
                                // Subcase 2b: word 0 reloaded from src + 0, word 1 forwarded
                                let candidate_src = candidate_src.or_else(|| {
                                    let s0 = parse_offset_access(rhs0)?;
                                    if s0.offset == 0
                                        && norm_expr(&s0.base) != norm_expr(&d0.base)
                                        && offset_vals
                                            .get(&(norm_expr(&s0.base), 4))
                                            .is_some_and(|v| v == &norm_val(rhs1))
                                    {
                                        Some(s0.base)
                                    } else {
                                        None
                                    }
                                });

                                if let Some(src_base) = candidate_src {
                                    let dst_ptr = if d0.offset == 0 {
                                        d0.base.clone()
                                    } else if d0.offset > 0 {
                                        format!("((char *) ({}) + 0x{:X})", d0.base, d0.offset)
                                    } else {
                                        format!("((char *) ({}) - 0x{:X})", d0.base, -d0.offset)
                                    };
                                    replacements.push(Replacement {
                                        start: cur.start,
                                        end: nxt.end,
                                        replacement: format!(
                                            "{}*({TYPEDEF_NAME} *) {dst_ptr} = *({TYPEDEF_NAME} *) ({src_base});\n",
                                            cur.indent
                                        ),
                                        needs_typedef: true,
                                    });
                                    matched_pair = true;
                                }
                            }
                        }
                    }
                }
            }
        }

        if matched_pair {
            idx += 2;
            continue;
        }

        // Record single-line assignments so subsequent pairs can match forwarded values.
        if let Some((lhs, rhs)) = split_plain_assign(&cur.text) {
            if let Some(m) = parse_member_access(lhs) {
                member_vals.insert((norm_expr(&m.base), m.field), norm_val(rhs));
            }
            if let Some(o) = parse_offset_access(lhs) {
                offset_vals.insert((norm_expr(&o.base), o.offset), norm_val(rhs));
            }
        }
        idx += 1;
    }

    replacements
}

fn byte_to_char_idx(s: &str, byte_idx: usize) -> usize {
    s[..byte_idx].chars().count()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let func_start = find(source, name).map(|(s, _)| s).unwrap_or(0);
    let inner_start = part.opening + 1;
    let inner_end = part.end;
    if inner_start >= inner_end || inner_end > source.len() {
        return vec![];
    }
    let body = to_string(&source[inner_start..inner_end]);
    let reps = find_replacements(&body);
    if reps.is_empty() {
        return vec![];
    }

    let source_str = to_string(source);
    let has_typedef = source_str.contains(TYPEDEF_NAME);
    let mut out = Vec::new();
    let mut seen: HashSet<Vec<char>> = HashSet::new();

    let apply_set = |indices: &[usize]| -> Vec<char> {
        let mut edits: Vec<(usize, usize, Vec<char>)> = Vec::new();
        let mut need_td = false;
        for &k in indices {
            let r = &reps[k];
            let s_c = inner_start + byte_to_char_idx(&body, r.start);
            let e_c = inner_start + byte_to_char_idx(&body, r.end);
            edits.push((s_c, e_c, cs(&r.replacement)));
            if r.needs_typedef {
                need_td = true;
            }
        }
        if need_td && !has_typedef {
            edits.push((func_start, func_start, cs(TYPEDEF_DECL)));
        }
        edit(source, &edits)
    };

    // 1. Combined child: all sites at once.
    let all_idx: Vec<usize> = (0..reps.len()).collect();
    let combined = apply_set(&all_idx);
    if combined != source && seen.insert(combined.clone()) {
        out.push((cs(FAMILY), combined));
    }

    // 2. Individual-site children when there are 2..=6 sites.
    if (2..=6).contains(&reps.len()) {
        for k in 0..reps.len() {
            let single = apply_set(&[k]);
            if single != source && seen.insert(single.clone()) {
                out.push((cs(FAMILY), single));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_forwarded_struct_copy.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovers_typed_member_forwarded_struct_copies() {
        let src = cs(
            "typedef struct { void (*fn)(void); s32 ctx; } AudioCallbackEntry;\n\
typedef struct { AudioCallbackEntry entries[4]; s32 count; } AudioCallbackSlot;\n\
extern AudioCallbackSlot gAudioEventCallbackTable[30];\n\
extern AudioCallbackEntry gCallbackEntryA;\n\
extern AudioCallbackEntry gCallbackEntryB;\n\
extern void func_80203FC4(void);\n\
extern void func_80204190(void);\n\
void initAudioEventCallbacks(void) {\n\
    gCallbackEntryA.fn = func_80203FC4;\n\
    gCallbackEntryA.ctx = 0;\n\
    gAudioEventCallbackTable[0].entries[gAudioEventCallbackTable[0].count].fn = func_80203FC4;\n\
    gAudioEventCallbackTable[0].entries[gAudioEventCallbackTable[0].count].ctx = gCallbackEntryA.ctx;\n\
    gAudioEventCallbackTable[0].count++;\n\
    gCallbackEntryB.fn = func_80204190;\n\
    gCallbackEntryB.ctx = 0;\n\
    gAudioEventCallbackTable[1].entries[gAudioEventCallbackTable[1].count].fn = func_80204190;\n\
    gAudioEventCallbackTable[1].entries[gAudioEventCallbackTable[1].count].ctx = gCallbackEntryB.ctx;\n\
    gAudioEventCallbackTable[1].count++;\n\
}\n",
        );
        let res = variants(&src, &cs("initAudioEventCallbacks"));
        assert!(!res.is_empty());
        let combined = to_string(&res[0].1);
        assert!(
            combined.contains(
                "gAudioEventCallbackTable[0].entries[gAudioEventCallbackTable[0].count] = gCallbackEntryA;"
            ),
            "got:\n{combined}"
        );
        assert!(
            combined.contains(
                "gAudioEventCallbackTable[1].entries[gAudioEventCallbackTable[1].count] = gCallbackEntryB;"
            ),
            "got:\n{combined}"
        );
        assert!(!combined.contains(TYPEDEF_NAME), "typed form should not emit typedef");
    }

    #[test]
    fn recovers_raw_offset_and_m2c_field_forwarded_struct_copies() {
        let src = cs(
            "void func_80203930(void) {\n\
    void *temp_t1;\n\
    *((s32 **) (((char *) (&gCallbackEntryA)) + 0)) = &func_80203FC4;\n\
    *((s32 *) (((char *) (&gCallbackEntryA)) + 4)) = 0;\n\
    temp_t1 = data_80256EA0 + ((*((s32 *) (((char *) data_80256EA0) + 0x20))) * 8);\n\
    *((s32 **) (((char *) temp_t1) + 0)) = &func_80203FC4;\n\
    *((s32 *) (((char *) temp_t1) + 4)) = (s32) (*((s32 *) (((char *) (&gCallbackEntryA)) + 4)));\n\
    M2C_FIELD(&gCallbackEntryB, void **, 0) = &func_80204190;\n\
    M2C_FIELD(&gCallbackEntryB, s32 *, 4) = 0;\n\
    M2C_FIELD(temp_t1, void **, 0x24) = &func_80204190;\n\
    M2C_FIELD(temp_t1, s32 *, 0x28) = (s32) M2C_FIELD(&gCallbackEntryB, s32 *, 4);\n\
}\n",
        );
        let res = variants(&src, &cs("func_80203930"));
        assert!(!res.is_empty());
        let combined = to_string(&res[0].1);
        assert!(combined.contains(TYPEDEF_DECL), "got:\n{combined}");
        assert!(
            combined.contains("*(__repair_pair_copy *) temp_t1 = *(__repair_pair_copy *) (&gCallbackEntryA);"),
            "got:\n{combined}"
        );
        assert!(
            combined.contains("*(__repair_pair_copy *) ((char *) (temp_t1) + 0x24) = *(__repair_pair_copy *) (&gCallbackEntryB);"),
            "got:\n{combined}"
        );
    }

    #[test]
    fn skips_unrelated_split_stores() {
        let src = cs(
            "void f(void) {\n\
    gA.fn = func_1;\n\
    gA.ctx = 0;\n\
    dst.fn = func_2;\n\
    dst.ctx = gA.ctx;\n\
}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty(), "must not rewrite when forwarded value differs");
    }
}
