//! cpp_inline_getter_field: rewrite a C++ chained pointer-field read (`obj->ptr->field`) through an inline getter on
//! the pointee struct (`inline T __get_field() { return field; }` / `obj->ptr->__get_field()`).
//!
//! Under IDO 7.1 NCC (`ido-7.1-ncc -O2`), reading `obj->ptr->field` in a guard right after `obj->ptr = gGlobal;`
//! burns an extra temporary register (`$t8`, shifting the load to `$t9` and every following `$t` temporary by +1),
//! whereas caching `obj->ptr` in a user local `Stage *p` fixes `$t8` but reserves a 4-byte stack home that pushes
//! CSE spills down by 4 bytes (`0x38($sp)` -> `0x34($sp)`). Calling an `inline` getter on the pointee struct avoids
//! both the extra `$t` temporary and the stack-home slot (hypothesis, unconfirmed in proprietary IDO source).
//!
//! Case: `aero-fighters-assaul/func_802FD264` (`updateShadowObj`, 103 insns, N64 `ido-7.1-ncc -O2`): `arg0->p->flag`
//! scored 60 (12 regalloc rows from `$t9` vs `$t8`), `Stage *p = arg0->p` scored 5 (5 stack-offset rows `0x34` vs
//! `0x38`), and `arg0->p->getFlag()` matched byte-identically (`60 -> 0`).
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cpp_inline_getter_field",
    families: &["cpp_inline_getter_field"],
    needs: &["source", "name"],
    order: 186,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cpp_inline_getter_field";
const MAX_VARIANTS: usize = 6;

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn is_cpp_source(src: &str) -> bool {
    src.contains("extern \"C\"") || src.contains("virtual ")
}

fn closing_paren(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in b.iter().enumerate().skip(open) {
        match c {
            b'(' => depth += 1,
            b')' => {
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

fn closing_brace(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in b.iter().enumerate().skip(open) {
        match c {
            b'{' => depth += 1,
            b'}' => {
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

fn function_body_span(src: &str, name: &str) -> Option<(usize, usize)> {
    let b = src.as_bytes();
    let mut from = 0;
    while let Some(p) = src[from..].find(name) {
        let at = from + p;
        from = at + name.len();
        if at > 0 && is_ident(b[at - 1]) {
            continue;
        }
        let rest = src[from..].trim_start();
        if !rest.starts_with('(') {
            continue;
        }
        let open_p = src.len() - rest.len();
        let close_p = closing_paren(b, open_p)?;
        let after = src[close_p + 1..].trim_start();
        if after.starts_with('{') {
            let open_b = src.len() - after.len();
            let close_b = closing_brace(b, open_b)?;
            return Some((open_b, close_b));
        }
    }
    None
}

/// Find `struct Name { ... };` and return `(open_brace, close_brace)`.
fn find_struct_def(src: &str, struct_name: &str) -> Option<(usize, usize)> {
    let b = src.as_bytes();
    let needle = format!("struct {struct_name}");
    let mut from = 0;
    while let Some(p) = src[from..].find(&needle) {
        let at = from + p;
        from = at + needle.len();
        if at > 0 && is_ident(b[at - 1]) {
            continue;
        }
        if from < b.len() && is_ident(b[from]) {
            continue;
        }
        let rest = src[from..].trim_start();
        if !rest.starts_with('{') {
            continue;
        }
        let open = src.len() - rest.len();
        let close = closing_brace(b, open)?;
        return Some((open, close));
    }
    None
}

/// Find the pointer type `Pointee` for a field `Pointee *ptr_field;` inside any struct definition.
fn find_pointer_field_type(src: &str, ptr_field: &str) -> Option<String> {
    for line in src.lines() {
        let t = line.trim();
        let Some(decl) = t.strip_suffix(';') else { continue };
        let Some(star) = decl.rfind('*') else { continue };
        let field = decl[star + 1..].trim();
        if field != ptr_field {
            continue;
        }
        let ty = decl[..star].trim();
        if ty.contains('(') || ty.contains('=') || ty.contains('*') {
            continue;
        }
        let ty = ty.strip_prefix("struct ").unwrap_or(ty).trim();
        if !ty.is_empty() && ty.bytes().all(is_ident) {
            return Some(ty.to_string());
        }
    }
    None
}

/// Find the scalar type of `member` inside `struct_body` (e.g. `u8 flag;` -> `u8`).
fn find_scalar_member_type(struct_body: &str, member: &str) -> Option<String> {
    for line in struct_body.lines() {
        let t = line.trim();
        let Some(decl) = t.strip_suffix(';') else { continue };
        if decl.contains('(') || decl.contains('[') || decl.contains('{') || decl.contains('=') {
            continue;
        }
        let mut parts = decl.split_whitespace();
        let first = parts.next()?;
        if first == "inline" || first == "virtual" || first == "static" {
            continue;
        }
        let rest: Vec<&str> = parts.collect();
        if rest.is_empty() {
            continue;
        }
        let last = *rest.last()?;
        let (stars, ident) = match last.rfind('*') {
            Some(pos) => (&last[..=pos], &last[pos + 1..]),
            None => ("", last),
        };
        if ident != member {
            continue;
        }
        let mut ty = String::from(first);
        for mid in &rest[..rest.len() - 1] {
            ty.push(' ');
            ty.push_str(mid);
        }
        if !stars.is_empty() {
            ty.push(' ');
            ty.push_str(stars);
        }
        return Some(ty);
    }
    None
}

fn read_ident_forward(b: &[u8], start: usize) -> Option<(usize, usize)> {
    if start >= b.len() || !is_ident(b[start]) || b[start].is_ascii_digit() {
        return None;
    }
    let mut end = start;
    while end < b.len() && is_ident(b[end]) {
        end += 1;
    }
    Some((start, end))
}

fn read_ident_backward(b: &[u8], end: usize) -> Option<(usize, usize)> {
    if end == 0 || !is_ident(b[end - 1]) {
        return None;
    }
    let mut start = end;
    while start > 0 && is_ident(b[start - 1]) {
        start -= 1;
    }
    if b[start].is_ascii_digit() {
        return None;
    }
    Some((start, end))
}

fn is_plain_read_site(src: &str, expr_start: usize, expr_end: usize) -> bool {
    let before = src[..expr_start].trim_end();
    if before.ends_with('&') && !before.ends_with("&&") {
        return false;
    }
    let after = src[expr_end..].trim_start();
    if after.starts_with('(') || after.starts_with('[') || after.starts_with("->") || after.starts_with('.') {
        return false;
    }
    if after.starts_with("++") || after.starts_with("--") {
        return false;
    }
    if after.starts_with('=') && !after.starts_with("==") {
        return false;
    }
    for op in ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="] {
        if after.starts_with(op) {
            return false;
        }
    }
    true
}

/// Find chained `obj->ptr->field` read occurrences inside `[body_start, body_end)`.
fn find_chained_reads(src: &str, body_start: usize, body_end: usize) -> Vec<(String, String, String)> {
    let b = src.as_bytes();
    let mut seen: Vec<(String, String, String)> = Vec::new();
    let mut i = body_start;
    while i + 2 < body_end {
        if &b[i..i + 2] == b"->" {
            if let (Some((o_s, o_e)), Some((p_s, p_e))) =
                (read_ident_backward(b, i), read_ident_forward(b, i + 2))
            {
                if p_e + 2 < body_end && &b[p_e..p_e + 2] == b"->" {
                    if let Some((f_s, f_e)) = read_ident_forward(b, p_e + 2) {
                        if is_plain_read_site(src, o_s, f_e) {
                            let key = (
                                src[o_s..o_e].to_string(),
                                src[p_s..p_e].to_string(),
                                src[f_s..f_e].to_string(),
                            );
                            if !seen.contains(&key) {
                                seen.push(key);
                            }
                        }
                    }
                }
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    seen
}

fn rewrite_chained_read(
    src: &str,
    body_start: usize,
    body_end: usize,
    obj: &str,
    ptr: &str,
    field: &str,
) -> Option<String> {
    let struct_name = find_pointer_field_type(src, ptr)?;
    let (s_open, s_close) = find_struct_def(src, &struct_name)?;
    let struct_body = &src[s_open + 1..s_close];
    let getter = format!("__get_{field}");
    if struct_body.contains(&getter) {
        return None;
    }
    let field_ty = find_scalar_member_type(struct_body, field)?;

    let pattern = format!("{obj}->{ptr}->{field}");
    let call = format!("{obj}->{ptr}->{getter}()");
    let b = src.as_bytes();
    let mut sites: Vec<(usize, usize)> = Vec::new();
    let mut pos = body_start;
    while let Some(rel) = src[pos..body_end].find(&pattern) {
        let start = pos + rel;
        let end = start + pattern.len();
        pos = end;
        if start > 0 && is_ident(b[start - 1]) {
            continue;
        }
        if end < b.len() && is_ident(b[end]) {
            continue;
        }
        if is_plain_read_site(src, start, end) {
            sites.push((start, end));
        }
    }
    if sites.is_empty() {
        return None;
    }

    let method = format!("    inline {field_ty} {getter}() {{ return {field}; }}\n");
    let mut out = src.to_string();
    // Apply replacements from back to front so byte indices stay valid.
    // Note: s_close is outside the function body (before it) or after it; collect all edits and sort descending.
    let mut edits: Vec<(usize, usize, String)> = sites
        .into_iter()
        .map(|(s, e)| (s, e, call.clone()))
        .collect();
    edits.push((s_close, s_close, method));
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    for (s, e, rep) in edits {
        out.replace_range(s..e, &rep);
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !is_cpp_source(&src) {
        return Vec::new();
    }
    let name: String = name.iter().collect();
    let Some((body_start, body_end)) = function_body_span(&src, &name) else {
        return Vec::new();
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for (obj, ptr, field) in find_chained_reads(&src, body_start, body_end) {
        if out.len() >= MAX_VARIANTS {
            break;
        }
        if let Some(rewritten) = rewrite_chained_read(&src, body_start, body_end, &obj, &ptr, &field)
        {
            let cand = cs(&rewritten);
            if cand != source && !out.iter().any(|(_, c)| *c == cand) {
                out.push((cs(FAMILY), cand));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cpp_inline_getter_field.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CPP_SRC: &str = "extern \"C\" {
void helper(void *);
}

struct Stage {
    u8 pad[0x716C];
    u8 flag;
};

extern \"C\" { extern Stage *gSlotBase; }

struct ShadowObj {
    Stage *p;
    u8 a9;
};

extern \"C\" void func_802FD264(ShadowObj *arg0) {
    arg0->p = gSlotBase;
    if (arg0->a9 != 0 && arg0->p->flag != 0) {
        helper(arg0->p);
    }
}
";

    #[test]
    fn rewrites_chained_struct_read_to_inline_getter() {
        let out = variants(&cs(CPP_SRC), &cs("func_802FD264"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, cs(FAMILY));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("inline u8 __get_flag() { return flag; }"));
        assert!(text.contains("if (arg0->a9 != 0 && arg0->p->__get_flag() != 0)"));
        assert!(text.contains("helper(arg0->p);"));
    }

    #[test]
    fn skips_plain_c_and_write_sites() {
        let plain_c = "struct Stage { u8 flag; };
struct Obj { struct Stage *p; };
void f(struct Obj *arg0) {
    if (arg0->p->flag != 0) {}
}
";
        assert!(variants(&cs(plain_c), &cs("f")).is_empty());

        let write_only = "extern \"C\" void f(ShadowObj *arg0);
struct Stage { u8 flag; };
struct ShadowObj { Stage *p; };
extern \"C\" void f(ShadowObj *arg0) {
    arg0->p->flag = 1;
}
";
        assert!(variants(&cs(write_only), &cs("f")).is_empty());
    }
}
