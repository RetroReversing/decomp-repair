//! Rust-only repair: stage a `(f32)(expr)` operand of a float `if` comparison into an `f32`
//! local, and (when an undersized `char spXX[0x38]`/`[0x3C]` matrix buffer sits below lower-offset
//! `spYY` scalars) combine it with promoting the buffer to `f32 spXX[4][4]` at the top of the
//! declaration block, placing the staged `f32` local right after it, sinking the lower `spYY`
//! scalars below it, and inlining single-assignment pointer temporaries.
//!
//! ```text
//! u8 *temp_v0;                         f32 sp58[4][4];
//! u8 sp53;                             f32 __stage_f32;
//! ...                                  u8 sp53;
//! char sp58[0x38];                     ...
//! if (lhs <= (f32)(f() - x)) {   ->    __stage_f32 = f() - x;
//!                                      if (__stage_f32 >= lhs) {
//! ```
//!
//! Why (N64 IDO 7.1 / IDO 7.1 NCC `-O2 -mips2`, `func_802F87F0` in Aero Fighters Assault):
//! When m2c inlines a narrowed `(f32)(double_call() - float_field)` into the RHS of an `if`
//! comparison, IDO allocates `$f16` for the LHS load and `$f10` for `cvt.s.d` (cascading to `$f18`
//! for later float constants), instead of `$f10` and `$f2` (`$f16` later). Staging the narrowed
//! expression into an `f32` local restores the exact float register allocation (score 33 -> 11 on
//! `ido-7.1`). Under `ido-7.1-ncc`, combining that with promoting `char sp58[0x38]` to `f32
//! sp58[4][4]`, placing the `f32` local directly below it (occupying `0x54..0x57`), sinking `u8
//! sp53..sp50` to `0x50..0x53`, and inlining `u8 *temp_v0` (which otherwise reserves a 4-byte
//! top-level IDO stack slot) yields a byte-identical match (score 36 -> 0).
use std::collections::HashSet;

use super::csource::find;
use super::declaration_front::declaration_block;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_float_compare_stage";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_ident(s: &str) -> bool {
    let bytes = s.as_bytes();
    !bytes.is_empty()
        && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
        && bytes.iter().all(|&b| is_ident_char(b))
}

fn sp_offset(ident: &str) -> Option<usize> {
    let hex = ident.strip_prefix("sp")?;
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    usize::from_str_radix(hex, 16).ok()
}

fn flip_cmp(cmp: &str) -> &'static str {
    match cmp {
        "<=" => ">=",
        ">=" => "<=",
        "<" => ">",
        ">" => "<",
        "==" => "==",
        "!=" => "!=",
        _ => ">=",
    }
}

/// Find matching closing parenthesis for `(` at `open_idx`.
fn matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.get(open_idx) != Some(&b'(') {
        return None;
    }
    let mut depth = 0usize;
    for (i, &b) in bytes[open_idx..].iter().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open_idx + i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Split `cond` at a single top-level relational operator (`<=`, `>=`, `<`, `>`, `==`, `!=`).
fn split_top_level_cmp(cond: &str) -> Option<(&str, &str, &str)> {
    let bytes = cond.as_bytes();
    let mut depth = 0usize;
    let mut i = 0usize;
    let mut found: Option<(usize, usize)> = None;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b'&' if depth == 0 && bytes.get(i + 1) == Some(&b'&') => return None,
            b'|' if depth == 0 && bytes.get(i + 1) == Some(&b'|') => return None,
            b'<' | b'>' | b'=' | b'!' if depth == 0 => {
                let two = bytes.get(i + 1) == Some(&b'=');
                if (bytes[i] == b'=' || bytes[i] == b'!') && !two {
                    i += 1;
                    continue;
                }
                if bytes[i] == b'<' && bytes.get(i + 1) == Some(&b'<') {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'>' && bytes.get(i + 1) == Some(&b'>') {
                    i += 2;
                    continue;
                }
                // Skip `->`
                if bytes[i] == b'>' && i > 0 && bytes[i - 1] == b'-' {
                    i += 1;
                    continue;
                }
                if found.is_some() {
                    return None;
                }
                let end = if two { i + 2 } else { i + 1 };
                found = Some((i, end));
                i = end;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    let (s, e) = found?;
    Some((cond[..s].trim(), &cond[s..e], cond[e..].trim()))
}

/// Strip an outer `(f32)(inner)` or `(float)(inner)` cast and return `inner` if it is a compound
/// expression (contains an operator or call, not a bare identifier/literal).
fn unwrap_f32_cast(expr: &str) -> Option<&str> {
    let t = expr.trim();
    let rest = t
        .strip_prefix("(f32)")
        .or_else(|| t.strip_prefix("(float)"))?
        .trim_start();
    if !rest.starts_with('(') {
        return None;
    }
    let close = matching_paren(rest, 0)?;
    if close + 1 != rest.len() {
        return None;
    }
    let inner = rest[1..close].trim();
    if inner.is_empty() || is_ident(inner) {
        return None;
    }
    if !inner.contains('(')
        && !inner.contains('+')
        && !inner.contains('-')
        && !inner.contains('*')
        && !inner.contains('/')
    {
        return None;
    }
    Some(inner)
}

#[derive(Clone, Debug)]
struct CompareSite {
    if_start: usize,
    cond_end: usize,
    indent: String,
    other: String,
    cmp: String,
    inner: String,
    cast_on_right: bool,
}

fn find_compare_sites(body: &str, body_start: usize) -> Vec<CompareSite> {
    let mut sites = Vec::new();
    let bytes = body.as_bytes();
    let mut pos = body_start;
    while pos + 3 < bytes.len() {
        let Some(rel) = body[pos..].find("if") else {
            break;
        };
        let i = pos + rel;
        let before_ok = i == 0 || !is_ident_char(bytes[i - 1]);
        let after_ok = bytes.get(i + 2).is_none_or(|&b| !is_ident_char(b));
        pos = i + 2;
        if !before_ok || !after_ok {
            continue;
        }
        let mut p = i + 2;
        while p < bytes.len() && bytes[p].is_ascii_whitespace() {
            p += 1;
        }
        if bytes.get(p) != Some(&b'(') {
            continue;
        }
        let Some(close) = matching_paren(body, p) else {
            continue;
        };
        let line_start = body[..i].rfind('\n').map_or(0, |n| n + 1);
        let leading = &body[line_start..i];
        if !leading.chars().all(|c| c == ' ' || c == '\t') {
            continue;
        }
        let cond = &body[p + 1..close];
        let Some((lhs, cmp, rhs)) = split_top_level_cmp(cond) else {
            continue;
        };
        if let Some(inner) = unwrap_f32_cast(rhs) {
            sites.push(CompareSite {
                if_start: i,
                cond_end: close + 1,
                indent: leading.to_string(),
                other: lhs.to_string(),
                cmp: cmp.to_string(),
                inner: inner.to_string(),
                cast_on_right: true,
            });
        } else if let Some(inner) = unwrap_f32_cast(lhs) {
            sites.push(CompareSite {
                if_start: i,
                cond_end: close + 1,
                indent: leading.to_string(),
                other: rhs.to_string(),
                cmp: cmp.to_string(),
                inner: inner.to_string(),
                cast_on_right: false,
            });
        }
    }
    sites
}

#[derive(Clone, Debug)]
struct CharMatrixDecl {
    decl_idx: usize,
    indent: String,
    name: String,
    sp_off: usize,
}

fn parse_undersized_char_matrix(decl_idx: usize, line: &str) -> Option<CharMatrixDecl> {
    let trimmed = line.trim();
    if !trimmed.ends_with(';') || trimmed.contains('=') || trimmed.contains(',') {
        return None;
    }
    let body = trimmed[..trimmed.len() - 1].trim();
    let open = body.find('[')?;
    let close = body.rfind(']')?;
    if close + 1 != body.len() || body[open + 1..close].contains('[') {
        return None;
    }
    let count_str = body[open + 1..close].trim();
    let count = if let Some(hex) = count_str
        .strip_prefix("0x")
        .or_else(|| count_str.strip_prefix("0X"))
    {
        usize::from_str_radix(hex, 16).ok()?
    } else {
        count_str.parse::<usize>().ok()?
    };
    if count != 0x38 && count != 0x3C {
        return None;
    }
    let prefix = body[..open].trim();
    let name_start = prefix
        .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .map_or(0, |i| i + 1);
    let name = &prefix[name_start..];
    let sp_off = sp_offset(name)?;
    let ty = prefix[..name_start].trim();
    if !matches!(ty, "char" | "s8" | "u8") {
        return None;
    }
    let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    Some(CharMatrixDecl {
        decl_idx,
        indent,
        name: name.to_string(),
        sp_off,
    })
}

fn parse_decl_ident(line: &str) -> Option<(String, bool)> {
    let t = line.trim();
    if !t.ends_with(';')
        || t.contains('[')
        || t.contains(',')
        || t.contains('=')
        || t.contains('(')
        || t.contains('{')
    {
        return None;
    }
    let body = t[..t.len() - 1].trim();
    let name_start = body
        .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .map_or(0, |i| i + 1);
    let name = &body[name_start..];
    let ty = body[..name_start].trim();
    if ty.is_empty() || !is_ident(name) {
        return None;
    }
    Some((name.to_string(), ty.ends_with('*')))
}

fn replace_ident_index(text: &str, var: &str, replacement: &str) -> String {
    let bytes = text.as_bytes();
    let vbytes = var.as_bytes();
    let mut out = String::with_capacity(text.len() + 32);
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i..].starts_with(vbytes) {
            let before_ok = i == 0 || !is_ident_char(bytes[i - 1]);
            let after_idx = i + vbytes.len();
            let after_ok = bytes.get(after_idx) == Some(&b'[');
            if before_ok && after_ok {
                out.push_str(replacement);
                i = after_idx;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn count_ident_occurrences(text: &str, var: &str) -> usize {
    let bytes = text.as_bytes();
    let vbytes = var.as_bytes();
    let mut count = 0usize;
    let mut i = 0usize;
    while i + vbytes.len() <= bytes.len() {
        if bytes[i..].starts_with(vbytes) {
            let before_ok = i == 0 || !is_ident_char(bytes[i - 1]);
            let after_ok = bytes
                .get(i + vbytes.len())
                .is_none_or(|&b| !is_ident_char(b));
            if before_ok && after_ok {
                count += 1;
                i += vbytes.len();
                continue;
            }
        }
        i += 1;
    }
    count
}

/// If `var` is assigned once in `stmt_text` (`var = <rhs>;`) and every other occurrence is
/// `var[...]`, remove the assignment line and substitute `(<rhs>)` for `var` at each index site.
fn try_inline_ptr_temp(stmt_text: &str, var: &str) -> Option<String> {
    let assign_prefix = format!("{var} = ");
    let mut assign_line_idx: Option<usize> = None;
    let mut rhs = String::new();
    let lines: Vec<&str> = stmt_text.split_inclusive('\n').collect();
    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix(&assign_prefix) {
            if let Some(expr) = rest.strip_suffix(';') {
                if assign_line_idx.is_some() {
                    return None;
                }
                assign_line_idx = Some(idx);
                rhs = expr.trim().to_string();
            }
        }
    }
    let idx = assign_line_idx?;
    if rhs.is_empty() || count_ident_occurrences(&rhs, var) > 0 {
        return None;
    }
    let mut remaining = String::with_capacity(stmt_text.len());
    for (i, line) in lines.iter().enumerate() {
        if i != idx {
            remaining.push_str(line);
        }
    }
    let total_uses = count_ident_occurrences(&remaining, var);
    if total_uses == 0 {
        return None;
    }
    let replaced = replace_ident_index(&remaining, var, &format!("({rhs})"));
    if count_ident_occurrences(&replaced, var) != 0 {
        return None;
    }
    Some(replaced)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else {
        return vec![];
    };
    let body: String = source[s..e].iter().collect();
    if body.contains("__stage_f32") {
        return vec![];
    }
    let Some((lines, a, b)) = declaration_block(&body) else {
        return vec![];
    };
    let decl_lines = &lines[a..b];
    if decl_lines.is_empty() {
        return vec![];
    }
    let prefix: String = lines[..a].concat();
    let suffix: String = lines[b..].concat();
    let sites = find_compare_sites(&suffix, 0);
    if sites.is_empty() {
        return vec![];
    }

    let decl_indent: String = decl_lines[0]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let stage_decl = format!("{decl_indent}f32 __stage_f32;\n");

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut push_cand = |new_body: String| {
        if new_body != body && seen.insert(new_body.clone()) && out.len() < LIMIT {
            let mut t: Vec<char> = source[..s].to_vec();
            t.extend(new_body.chars());
            t.extend_from_slice(&source[e..]);
            out.push((cs(FAMILY), t));
        }
    };

    let apply_site = |text: &str, site: &CompareSite, flip: bool| -> String {
        let cond_str = if flip {
            format!("__stage_f32 {} {}", flip_cmp(&site.cmp), site.other)
        } else if site.cast_on_right {
            format!("{} {} __stage_f32", site.other, site.cmp)
        } else {
            format!("__stage_f32 {} {}", site.cmp, site.other)
        };
        let rep = format!(
            "__stage_f32 = {};\n{}if ({})",
            site.inner, site.indent, cond_str
        );
        let mut res = String::with_capacity(text.len() + rep.len());
        res.push_str(&text[..site.if_start]);
        res.push_str(&rep);
        res.push_str(&text[site.cond_end..]);
        res
    };

    // Detect an undersized `char spXX[0x38]`/`[0x3C]` matrix buffer with lower-offset `spYY`
    // scalars declared before it.
    let matrix_opt = decl_lines
        .iter()
        .enumerate()
        .find_map(|(i, l)| parse_undersized_char_matrix(i, l));

    for site in sites.iter().take(2) {
        // 1. Pure float-compare staging (flipped and same-order).
        for flip in [true, false] {
            let new_suffix = apply_site(&suffix, site, flip);
            let mut new_decls: Vec<String> = decl_lines.to_vec();
            new_decls.push(stage_decl.clone());
            let new_body = format!("{prefix}{}{new_suffix}", new_decls.concat());
            push_cand(new_body);
        }

        // 2. Combined IDO layout child: promote `char spXX[0x38]` -> `f32 spXX[4][4]` at top,
        //    place `f32 __stage_f32;` directly below it, sink lower `spYY` scalars below
        //    `__stage_f32`, and inline single-assignment pointer temporaries.
        if let Some(ref mat) = matrix_opt {
            let mut inlined_suffix_base = suffix.clone();
            let mut removed_ptr_indices: HashSet<usize> = HashSet::new();
            for (i, l) in decl_lines.iter().enumerate() {
                if let Some((ident, is_ptr)) = parse_decl_ident(l) {
                    if is_ptr && ident.starts_with("temp_") {
                        if let Some(next) = try_inline_ptr_temp(&inlined_suffix_base, &ident) {
                            inlined_suffix_base = next;
                            removed_ptr_indices.insert(i);
                        }
                    }
                }
            }

            let new_sites = find_compare_sites(&inlined_suffix_base, 0);
            let Some(new_site) = new_sites.first() else {
                continue;
            };

            let mat_line = format!("{}f32 {}[4][4];\n", mat.indent, mat.name);
            let mut lower_sp: Vec<String> = Vec::new();
            let mut other_decls: Vec<String> = Vec::new();
            for (i, l) in decl_lines.iter().enumerate() {
                if i == mat.decl_idx || removed_ptr_indices.contains(&i) {
                    continue;
                }
                if let Some((ident, _)) = parse_decl_ident(l) {
                    if let Some(off) = sp_offset(&ident) {
                        if off < mat.sp_off {
                            lower_sp.push(l.clone());
                            continue;
                        }
                    }
                }
                other_decls.push(l.clone());
            }

            let mut combined_decls: Vec<String> = Vec::with_capacity(decl_lines.len() + 1);
            combined_decls.push(mat_line);
            combined_decls.push(stage_decl.clone());
            combined_decls.extend(lower_sp);
            combined_decls.extend(other_decls);

            for flip in [true, false] {
                let new_suffix = apply_site(&inlined_suffix_base, new_site, flip);
                let new_body = format!("{prefix}{}{new_suffix}", combined_decls.concat());
                push_cand(new_body);
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_float_compare_stage.variants" => {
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
    fn stages_f32_compare_and_promotes_matrix_layout() {
        let src = "\
void func_802F87F0(void *arg0) {
    u8 *temp_v0;
    u8 sp53;
    u8 sp52;
    u8 sp51;
    u8 sp50;
    char sp58[0x38];

    if (*(f32 *)(*(s8 **)((s8 *)arg0 + 0x44) + 4) <= (f32)(func_80207130(0) - *(f32 *)((s8 *)arg0 + 0x20))) {
        *((s8 *)arg0 + 0x1C) = 0;
    }
    func_8022331C();
    func_8022A848(sp58, 16.0f, 304.0f, 16.0f, 224.0f);
    temp_v0 = *(u8 **)((s8 *)arg0 + 0x44);
    sp53 = temp_v0[0];
    sp52 = temp_v0[1];
    sp51 = temp_v0[2];
    sp50 = temp_v0[3];
    func_8021F4E4();
}
";
        let res = variants(&cs(src), &cs("func_802F87F0"));
        assert!(!res.is_empty());
        assert!(res.iter().all(|(f, _)| f.iter().collect::<String>() == FAMILY));

        let cands: Vec<String> = res
            .iter()
            .map(|(_, c)| c.iter().collect::<String>())
            .collect();
        // Pure staged compare candidate
        assert!(cands.iter().any(|c| {
            c.contains("f32 __stage_f32;")
                && c.contains("__stage_f32 = func_80207130(0) - *(f32 *)((s8 *)arg0 + 0x20);")
                && c.contains("if (__stage_f32 >= *(f32 *)(*(s8 **)((s8 *)arg0 + 0x44) + 4))")
        }));
        // Combined matrix promote + stage + scalar sink + temp_v0 inline candidate
        assert!(cands.iter().any(|c| {
            c.contains("    f32 sp58[4][4];\n    f32 __stage_f32;\n    u8 sp53;")
                && !c.contains("temp_v0")
                && c.contains("sp53 = (*(u8 **)((s8 *)arg0 + 0x44))[0];")
        }));
    }

    #[test]
    fn ignores_if_without_f32_cast() {
        let src = "\
void f(f32 a, f32 b) {
    f32 x;
    if (a <= b) {
        x = a;
    }
}
";
        let res = variants(&cs(src), &cs("f"));
        assert!(res.is_empty());
    }
}
