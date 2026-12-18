//! Rust-only repair: inline the member-object pointer temporary while keeping the vtable pointer
//! in a local variable on an IDO 7.1 cfront/edgcpfe indirect virtual call, and order the `this`
//! adjustment as `obj + M2C_FIELD(vt, s16 *, K)`.
//!
//! Form 1 (m2c two-temporary shape):
//! ```text
//! u8 *temp_v1;
//! void *temp_v0;
//! temp_v1 = M2C_FIELD(arg0, M2C_UNK **, 0xDC);
//! temp_v0 = M2C_FIELD(temp_v1, M2C_UNK **, 0x1A0);
//! M2C_FIELD(temp_v0, FN, 0x64)(M2C_FIELD(temp_v0, s16 *, 0x60) + temp_v1, sp6C);
//!   ->
//! void *temp_v0;
//! temp_v0 = M2C_FIELD(M2C_FIELD(arg0, u8 **, 0xDC), void **, 0x1A0);
//! M2C_FIELD(temp_v0, FN, 0x64)(M2C_FIELD(arg0, u8 **, 0xDC) + M2C_FIELD(temp_v0, s16 *, 0x60), sp6C);
//! ```
//!
//! Form 2 (fully inlined nested `M2C_FIELD` shape):
//! ```text
//! M2C_FIELD(M2C_FIELD(M2C_FIELD(arg0, u8 **, 0xDC), u8 **, 0x1A0), FN, 0x64)(
//!     (void *)((s32)M2C_FIELD(M2C_FIELD(M2C_FIELD(arg0, u8 **, 0xDC), u8 **, 0x1A0), s16 *, 0x60)
//!              + (s32)M2C_FIELD(arg0, u8 **, 0xDC)), sp6C);
//!   ->
//! void *vt;
//! ...
//! vt = M2C_FIELD(M2C_FIELD(arg0, u8 **, 0xDC), void **, 0x1A0);
//! M2C_FIELD(vt, FN, 0x64)(M2C_FIELD(arg0, u8 **, 0xDC) + M2C_FIELD(vt, s16 *, 0x60), sp6C);
//! ```
//!
//! Why (hypothesis from measured IDO 7.1 `-O2 -mips2 -G 0` on `func_802D6698` in Aero Fighters
//! Assault, score 25 -> 5 -> 0):
//! When both the member-object pointer and vtable pointer are locals (or both are inlined), IDO 7.1
//! assigns the object pointer to `$v0` and the vtable pointer to `$v1`. Keeping only the vtable
//! pointer in a local variable gives it `$v0` and leaves the reloaded/CSE'd object pointer in
//! `$v1`, and writing `ptr + off` (rather than `(s32)off + (s32)ptr` or `off + ptr`) emits
//! `addu $a0, $t2, $v1` matching the target's operand order.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_vtable_inline_obj_local_vt",
    families: &["ido_vtable_inline_obj_local_vt"],
    needs: &["source", "name"],
    order: 186,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_vtable_inline_obj_local_vt";

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn words(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(p) = text[from..].find(word) {
        let at = from + p;
        let end = at + word.len();
        if (at == 0 || !is_ident(b[at - 1])) && (end == b.len() || !is_ident(b[end])) {
            out.push(at);
        }
        from = end;
    }
    out
}

fn closing(b: &[u8], open: usize) -> Option<usize> {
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

fn arg_end(b: &[u8], from: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in b.iter().enumerate().skip(from) {
        match c {
            b'(' => depth += 1,
            b')' if depth == 0 => return Some(i),
            b')' => depth -= 1,
            b',' if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

fn line_starts(body: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut at = 0;
    for l in body.split('\n') {
        out.push((at, l));
        at += l.len() + 1;
    }
    out
}

/// Split top-level comma-separated arguments of `inner`.
fn split_top_args(inner: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, c) in inner.bytes().enumerate() {
        match c {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b',' if depth == 0 => {
                out.push(inner[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(inner[start..].trim());
    out
}

/// Parse `M2C_FIELD(expr, type, off)` at the exact start of `s`, returning `(expr, type, off, end_idx)`.
fn parse_m2c_field(s: &str) -> Option<(&str, &str, &str, usize)> {
    if !s.starts_with("M2C_FIELD(") {
        return None;
    }
    let close = closing(s.as_bytes(), "M2C_FIELD".len())?;
    let inner = &s["M2C_FIELD(".len()..close];
    let parts = split_top_args(inner);
    if parts.len() != 3 {
        return None;
    }
    Some((parts[0], parts[1], parts[2], close + 1))
}

fn apply_cuts(body: &str, mut cuts: Vec<(usize, usize, String)>) -> String {
    cuts.sort_by_key(|c| c.0);
    let mut out = String::with_capacity(body.len() + 64);
    let mut at = 0;
    for (s, e, r) in cuts {
        if s < at {
            continue;
        }
        out.push_str(&body[at..s]);
        out.push_str(&r);
        at = e;
    }
    out.push_str(&body[at..]);
    out
}

/// Form 1: inline `obj` temporary into `vt = M2C_FIELD(obj, ..., OFF2)` and the virtual call's `this` arg.
fn rewrite_two_temp(body: &str) -> Option<String> {
    let lines = line_starts(body);
    for (ls, line) in &lines {
        let t = line.trim();
        let Some(eq) = t.find(" = M2C_FIELD(") else {
            continue;
        };
        let obj = t[..eq].trim();
        if obj.is_empty() || !obj.bytes().all(is_ident) {
            continue;
        }
        let rhs = &t[eq + 3..];
        let Some(rhs_no_semi) = rhs.strip_suffix(';') else {
            continue;
        };
        let Some((base, _ty1, off1, end1)) = parse_m2c_field(rhs_no_semi) else {
            continue;
        };
        if end1 != rhs_no_semi.len() || !base.bytes().all(is_ident) {
            continue;
        }
        let obj_assign_start = *ls;
        let obj_assign_end = (*ls + line.len() + 1).min(body.len());

        // Find `vt = M2C_FIELD(obj, ..., OFF2);`
        let mut vt_match: Option<(usize, usize, &str, &str, &str)> = None;
        for (vls, vline) in &lines {
            if *vls <= obj_assign_start {
                continue;
            }
            let vt_t = vline.trim();
            let Some(veq) = vt_t.find(" = M2C_FIELD(") else {
                continue;
            };
            let vt = vt_t[..veq].trim();
            if vt.is_empty() || !vt.bytes().all(is_ident) || vt == obj {
                continue;
            }
            let vrhs = &vt_t[veq + 3..];
            let Some(vrhs_no_semi) = vrhs.strip_suffix(';') else {
                continue;
            };
            let Some((vbase, _vty, voff, vend)) = parse_m2c_field(vrhs_no_semi) else {
                continue;
            };
            if vend == vrhs_no_semi.len() && vbase == obj {
                let indent = &vline[..vline.len() - vline.trim_start().len()];
                vt_match = Some((*vls, (*vls + vline.len()).min(body.len()), vt, voff, indent));
                break;
            }
        }
        let Some((vt_ls, vt_le, vt, off2, vt_indent)) = vt_match else {
            continue;
        };

        // Find `M2C_FIELD(vt, FN, K+4)(M2C_FIELD(vt, s16 *, K) + obj, ...)` or `obj + M2C_FIELD(vt, s16 *, K)`
        let call_prefix = format!("M2C_FIELD({vt}, ");
        let Some(rel_call) = body[vt_le..].find(&call_prefix) else {
            continue;
        };
        let call_at = vt_le + rel_call;
        let b = body.as_bytes();
        let Some(fclose) = closing(b, call_at + "M2C_FIELD".len()) else {
            continue;
        };
        if b.get(fclose + 1) != Some(&b'(') {
            continue;
        }
        let arg0_start = fclose + 2;
        let Some(arg0_end) = arg_end(b, arg0_start) else {
            continue;
        };
        let arg0 = body[arg0_start..arg0_end].trim();

        // Check `M2C_FIELD(vt, s16 *, K) + obj` or `obj + M2C_FIELD(vt, s16 *, K)`
        let s16_head = format!("M2C_FIELD({vt}, s16 *, ");
        let Some(s16_rel) = arg0.find(&s16_head) else {
            continue;
        };
        let Some((_, _, k_off, s16_len)) = parse_m2c_field(&arg0[s16_rel..]) else {
            continue;
        };
        let s16_expr = &arg0[s16_rel..s16_rel + s16_len];
        let is_expected_sum = arg0 == format!("{s16_expr} + {obj}") || arg0 == format!("{obj} + {s16_expr}");
        if !is_expected_sum {
            continue;
        }

        // Verify `obj` is used ONLY in: optional declaration, its assignment, `vt = ...`, and `arg0`
        let uses = words(body, obj);
        let mut decl_cut: Option<(usize, usize)> = None;
        let mut ok = true;
        for &u in &uses {
            if u >= obj_assign_start && u < obj_assign_end {
                continue;
            }
            if u >= vt_ls && u < vt_le {
                continue;
            }
            if u >= arg0_start && u < arg0_end {
                continue;
            }
            let s = body[..u].rfind('\n').map_or(0, |p| p + 1);
            let e = body[u..].find('\n').map_or(body.len(), |p| u + p);
            let l = body[s..e].trim();
            if u < obj_assign_start && l.ends_with(&format!("{obj};")) && !l.contains('=') && !l.contains('(') {
                decl_cut = Some((s, (e + 1).min(body.len())));
            } else {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }

        let obj_expr = format!("M2C_FIELD({base}, u8 **, {off1})");
        let new_vt_line = format!("{vt_indent}{vt} = M2C_FIELD({obj_expr}, void **, {off2});");
        let new_arg0 = format!("{obj_expr} + M2C_FIELD({vt}, s16 *, {k_off})");

        let mut cuts = vec![
            (obj_assign_start, obj_assign_end, String::new()),
            (vt_ls, vt_le, new_vt_line),
            (arg0_start, arg0_end, new_arg0),
        ];
        if let Some((ds, de)) = decl_cut {
            cuts.push((ds, de, String::new()));
        }
        return Some(apply_cuts(body, cuts));
    }
    None
}

/// Form 2: hoist nested `M2C_FIELD(M2C_FIELD(base, T1, OFF1), T2, OFF2)` in a virtual call into a local `void *vt;`.
fn rewrite_inlined_nested(body: &str) -> Option<String> {
    let mut search_from = 0;
    while let Some(rel) = body[search_from..].find("M2C_FIELD(M2C_FIELD(M2C_FIELD(") {
        let call_at = search_from + rel;
        search_from = call_at + 10;
        let Some((vt_expr, fn_ty, fn_off, call_field_end)) = parse_m2c_field(&body[call_at..]) else {
            continue;
        };
        let b = body.as_bytes();
        if b.get(call_at + call_field_end) != Some(&b'(') {
            continue;
        }
        let Some((obj_expr, _ty2, off2, vt_end)) = parse_m2c_field(vt_expr) else {
            continue;
        };
        if vt_end != vt_expr.len() {
            continue;
        }
        let Some((base, _ty1, off1, obj_end)) = parse_m2c_field(obj_expr) else {
            continue;
        };
        if obj_end != obj_expr.len() || !base.bytes().all(is_ident) {
            continue;
        }
        let arg0_start = call_at + call_field_end + 1;
        let Some(arg0_end) = arg_end(b, arg0_start) else {
            continue;
        };
        let arg0 = body[arg0_start..arg0_end].trim();
        // Look for `M2C_FIELD(<vt_expr>, s16 *, K)` inside `arg0`
        let Some(s16_rel) = arg0.find("M2C_FIELD(") else {
            continue;
        };
        let Some((s16_vt, s16_ty, k_off, _)) = parse_m2c_field(&arg0[s16_rel..]) else {
            continue;
        };
        if s16_vt != vt_expr || s16_ty != "s16 *" || !arg0.contains(obj_expr) {
            continue;
        }

        // Find the enclosing `{` to insert `void *vt;` (picking an unused identifier).
        let vt_name = if words(body, "vt").is_empty() {
            "vt"
        } else if words(body, "vt_local").is_empty() {
            "vt_local"
        } else {
            continue;
        };

        let mut depth = 0i32;
        let mut block_open = None;
        for (i, &c) in b[..call_at].iter().enumerate().rev() {
            match c {
                b'}' => depth += 1,
                b'{' => {
                    if depth == 0 {
                        block_open = Some(i);
                        break;
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
        let Some(open_brace) = block_open else {
            continue;
        };
        let decl_pos = body[open_brace..]
            .find('\n')
            .map_or(open_brace + 1, |p| open_brace + p + 1);
        let stmt_line_start = body[..call_at].rfind('\n').map_or(0, |p| p + 1);
        let indent = &body[stmt_line_start..call_at];
        if !indent.bytes().all(|c| c == b' ' || c == b'\t') {
            continue;
        }

        let canonical_obj = format!("M2C_FIELD({base}, u8 **, {off1})");
        let decl_line = format!("{indent}void *{vt_name};\n");
        let assign_and_call = format!(
            "{vt_name} = M2C_FIELD({canonical_obj}, void **, {off2});\n\
             {indent}M2C_FIELD({vt_name}, {fn_ty}, {fn_off})({canonical_obj} + M2C_FIELD({vt_name}, s16 *, {k_off})"
        );
        let cuts = vec![
            (decl_pos, decl_pos, decl_line),
            (call_at, arg0_end, assign_and_call),
        ];
        return Some(apply_cuts(body, cuts));
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let src: String = source.iter().collect();
    let fs_b = source[..fs].iter().collect::<String>().len();
    let fe_b = fs_b + source[fs..fe].iter().collect::<String>().len();
    let body = &src[fs_b..fe_b];

    let rewritten = rewrite_two_temp(body).or_else(|| rewrite_inlined_nested(body));
    let Some(new_body) = rewritten else {
        return vec![];
    };
    if new_body == body {
        return vec![];
    }
    let mut out = String::with_capacity(src.len() + 64);
    out.push_str(&src[..fs_b]);
    out.push_str(&new_body);
    out.push_str(&src[fe_b..]);
    vec![(cs(FAMILY), out.chars().collect())]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_vtable_inline_obj_local_vt.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, func: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs(func))
            .into_iter()
            .map(|(f, t)| (f.into_iter().collect(), t.into_iter().collect()))
            .collect()
    }

    #[test]
    fn inlines_obj_temp_and_keeps_local_vt_in_two_temp_form() {
        let src = "\
void f(u8 *arg0, s32 *sp6C) {
    u8 *temp_v1;
    void *temp_v0;

    temp_v1 = M2C_FIELD(arg0, M2C_UNK **, 0xDC);
    temp_v0 = M2C_FIELD(temp_v1, M2C_UNK **, 0x1A0);
    M2C_FIELD(temp_v0, M2C_UNK (**)(void *, s32 *), 0x64)(M2C_FIELD(temp_v0, s16 *, 0x60) + temp_v1, sp6C);
}
";
        let got = run(src, "f");
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].0, FAMILY);
        let out = &got[0].1;
        assert!(!out.contains("temp_v1"), "{out}");
        assert!(out.contains("void *temp_v0;"), "{out}");
        assert!(
            out.contains("temp_v0 = M2C_FIELD(M2C_FIELD(arg0, u8 **, 0xDC), void **, 0x1A0);"),
            "{out}"
        );
        assert!(
            out.contains("M2C_FIELD(temp_v0, M2C_UNK (**)(void *, s32 *), 0x64)(M2C_FIELD(arg0, u8 **, 0xDC) + M2C_FIELD(temp_v0, s16 *, 0x60), sp6C);"),
            "{out}"
        );
    }

    #[test]
    fn hoists_vt_local_from_fully_inlined_nested_call() {
        let src = "\
void f(u8 *arg0, s32 *sp6C) {
    if (arg0 != 0) {
        f32 x;
        M2C_FIELD(M2C_FIELD(M2C_FIELD(arg0, u8 **, 0xDC), u8 **, 0x1A0), M2C_UNK (**)(void *, s32 *), 0x64)((void *)((s32)M2C_FIELD(M2C_FIELD(M2C_FIELD(arg0, u8 **, 0xDC), u8 **, 0x1A0), s16 *, 0x60) + (s32)M2C_FIELD(arg0, u8 **, 0xDC)), sp6C);
    }
}
";
        let got = run(src, "f");
        assert_eq!(got.len(), 1, "{got:?}");
        let out = &got[0].1;
        assert!(out.contains("        void *vt;\n"), "{out}");
        assert!(
            out.contains("        vt = M2C_FIELD(M2C_FIELD(arg0, u8 **, 0xDC), void **, 0x1A0);\n"),
            "{out}"
        );
        assert!(
            out.contains("        M2C_FIELD(vt, M2C_UNK (**)(void *, s32 *), 0x64)(M2C_FIELD(arg0, u8 **, 0xDC) + M2C_FIELD(vt, s16 *, 0x60), sp6C);"),
            "{out}"
        );
    }

    #[test]
    fn skips_when_obj_temp_has_other_uses() {
        let src = "\
void g(void *);
void f(u8 *arg0, s32 *sp6C) {
    u8 *temp_v1;
    void *temp_v0;

    temp_v1 = M2C_FIELD(arg0, M2C_UNK **, 0xDC);
    temp_v0 = M2C_FIELD(temp_v1, M2C_UNK **, 0x1A0);
    M2C_FIELD(temp_v0, M2C_UNK (**)(void *, s32 *), 0x64)(M2C_FIELD(temp_v0, s16 *, 0x60) + temp_v1, sp6C);
    g(temp_v1);
}
";
        assert!(run(src, "f").is_empty());
    }
}
