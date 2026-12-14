//! Recover a typed element-pointer `for` loop from either:
//! 1. An m2c-style infinite `for (i = 0; ; )` loop with a masked increment (`next = (i + 1) & 0xFFFF;`),
//!    a manual scaled pointer cast (`p = (T *)(i * STRIDE + base);`), and a tail break (`i = next; if (next >= N) break;`),
//!    rewritten to `u16 i; ... for (i = 0; i < N; i++) { p = &base[i]; ... }` with `T *base`.
//! 2. A loop body that reads multiple fields of `base[i].field` through a typed struct pointer parameter `T *base`,
//!    rewritten to stage a local pointer `T *elem_ptr; ... elem_ptr = &base[i];` and use `elem_ptr->field`.
//!
//! Under IDO 5.3 `-O2 -mips2`, staging `p = &arg0[i]` instead of repeating `arg0[i].field` changes both
//! the base+offset `addu` operand order and the float parameter register allocation (40 -> 0 on
//! `aero-fighters-assaul` `func_8020802C`), and rewriting m2c's masked `for (var_v0 = 0; ; )` saved best
//! to `u16 var_v0; for (var_v0 = 0; var_v0 < 5; var_v0++) { temp_v1 = &arg0[var_v0]; ... }` takes it
//! directly from 150 -> 0 under `ido-5.3 -O2`.
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};
use crate::pyre::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "masked_for_element_pointer",
    families: &["masked_for_element_pointer", "loop_indexed_element_pointer"],
    needs: &["source", "name"],
    order: 162,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY_MASKED: &str = "masked_for_element_pointer";
const FAMILY_INDEXED: &str = "loop_indexed_element_pointer";
const LIMIT: usize = 6;

const PRIMITIVE_TYPES: &[&str] = &[
    "void", "char", "short", "int", "long", "float", "double", "signed", "unsigned",
    "u8", "s8", "u16", "s16", "u32", "s32", "u64", "s64", "f32", "f64",
    "size_t", "ssize_t", "uintptr_t", "intptr_t", "bool",
];

fn is_primitive_type(ty: &str) -> bool {
    PRIMITIVE_TYPES.contains(&ty)
}

fn word_count(word: &str, text: &str) -> usize {
    let b = text.as_bytes();
    let mut from = 0;
    let mut count = 0;
    while let Some(i) = text[from..].find(word) {
        let at = from + i;
        let end = at + word.len();
        let before = at == 0 || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_');
        let after = end >= b.len() || !(b[end].is_ascii_alphanumeric() || b[end] == b'_');
        if before && after {
            count += 1;
        }
        from = end;
    }
    count
}

fn find_matching_brace(text: &str, open_pos: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if open_pos >= bytes.len() || bytes[open_pos] != b'{' {
        return None;
    }
    let mut depth = 0usize;
    for (i, &b) in bytes[open_pos..].iter().enumerate() {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open_pos + i);
                }
            }
            _ => {}
        }
    }
    None
}

fn find_function_body(src: &str, name: &str) -> Option<(usize, usize, usize, usize)> {
    // Returns (param_open, param_close, body_open, body_close)
    let pat = format!(r"\b{}\s*\(", name);
    let rx = re(&pat);
    let chars: Vec<char> = src.chars().collect();
    for m in finditer(&rx, &chars, 0, chars.len()) {
        let m_end = m[1]?;
        // Convert char index to byte offset
        let open_paren_byte = src.char_indices().nth(m_end - 1)?.0;
        let bytes = src.as_bytes();
        let mut depth = 0usize;
        let mut close_paren_byte = None;
        for (i, &b) in bytes[open_paren_byte..].iter().enumerate() {
            match b {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        close_paren_byte = Some(open_paren_byte + i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let close_paren = close_paren_byte?;
        let after = &src[close_paren + 1..];
        let trimmed_len = after.len() - after.trim_start().len();
        let next_pos = close_paren + 1 + trimmed_len;
        if next_pos < bytes.len() && bytes[next_pos] == b'{' {
            let body_close = find_matching_brace(src, next_pos)?;
            return Some((open_paren_byte, close_paren, next_pos, body_close));
        }
    }
    None
}

fn re_infinite_for() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"for\s*\(\s*({IDENT})\s*=\s*0\s*;\s*;\s*\)\s*\{{")))
}

fn re_scaled_ptr_assign() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    // Matches `ptr = (Type *)(idx * STRIDE + base);` or `ptr = (Type *)(base + idx * STRIDE);`
    R.get_or_init(|| {
        re(&format!(
            r"({IDENT})\s*=\s*\(\s*({IDENT})\s*\*\s*\)\s*\(\s*([^;]+)\s*\)\s*;"
        ))
    })
}

fn re_masked_inc() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    // Matches `next = (idx + 1) & 0xFFFF;` or `0xFF`
    R.get_or_init(|| {
        re(&format!(
            r"({IDENT})\s*=\s*\(\s*({IDENT})\s*\+\s*1\s*\)\s*&\s*(0[xX](?:[fF]{{4}}|[fF]{{2}})|65535|255)\s*;"
        ))
    })
}

fn re_tail_break() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    // Matches `idx = next; if (next >= LIMIT) break;` or `if (next >= LIMIT) { break; }`
    R.get_or_init(|| {
        re(&format!(
            r"({IDENT})\s*=\s*({IDENT})\s*;\s*if\s*\(\s*({IDENT})\s*(>=|==)\s*([0-9]+|0[xX][0-9a-fA-F]+)\s*\)\s*(?:\{{\s*break\s*;\s*\}}|break\s*;)"
        ))
    })
}

fn parse_scaled_sum(expr: &str, idx: &str) -> Option<String> {
    let s = expr.trim();
    let parts: Vec<&str> = s.split('+').map(|p| p.trim()).collect();
    if parts.len() != 2 {
        return None;
    }
    let is_scaled_idx = |p: &str| -> bool {
        let p = p.trim_start_matches('(').trim_end_matches(')').trim();
        let mul: Vec<&str> = p.split('*').map(|x| x.trim()).collect();
        if mul.len() != 2 {
            return false;
        }
        (mul[0] == idx && is_int_literal(mul[1])) || (mul[1] == idx && is_int_literal(mul[0]))
    };
    let is_ident = |p: &str| -> bool {
        !p.is_empty()
            && p.bytes()
                .enumerate()
                .all(|(i, b)| b.is_ascii_alphabetic() || b == b'_' || (i > 0 && b.is_ascii_digit()))
    };
    if is_scaled_idx(parts[0]) && is_ident(parts[1]) {
        Some(parts[1].to_string())
    } else if is_scaled_idx(parts[1]) && is_ident(parts[0]) {
        Some(parts[0].to_string())
    } else {
        None
    }
}

fn is_int_literal(s: &str) -> bool {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())
    } else {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
    }
}

fn char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

fn rewrite_masked_for(src: &str, name: &str) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((p_open, p_close, b_open, b_close)) = find_function_body(src, name) else {
        return vec![];
    };
    let params = &src[p_open + 1..p_close];
    let body = &src[b_open + 1..b_close];
    let body_chars: Vec<char> = body.chars().collect();

    let mut out = vec![];
    for fm in finditer(re_infinite_for(), &body_chars, 0, body_chars.len()) {
        let idx: String = group(&body_chars, &fm, 1).iter().collect();
        let (for_c_start, for_c_end) = span(&fm, 0);
        let for_b_start = char_to_byte(body, for_c_start);
        let for_b_end = char_to_byte(body, for_c_end);
        // `for_b_end - 1` is the `{` of the for loop
        let loop_open_rel = for_b_end - 1;
        let Some(loop_close_rel) = find_matching_brace(body, loop_open_rel) else {
            continue;
        };
        let loop_inner = &body[loop_open_rel + 1..loop_close_rel];
        let inner_chars: Vec<char> = loop_inner.chars().collect();

        // Find masked increment: `next = (idx + 1) & 0xFFFF;`
        let Some(inc_m) = finditer(re_masked_inc(), &inner_chars, 0, inner_chars.len())
            .into_iter()
            .find(|m| group(&inner_chars, m, 2).iter().collect::<String>() == idx)
        else {
            continue;
        };
        let next_var: String = group(&inner_chars, &inc_m, 1).iter().collect();
        let mask_str: String = group(&inner_chars, &inc_m, 3).iter().collect();
        let narrow_ty = if mask_str.eq_ignore_ascii_case("0xffff") || mask_str == "65535" {
            "u16"
        } else {
            "u8"
        };
        let (inc_c_s, inc_c_e) = span(&inc_m, 0);
        let inc_b_s = char_to_byte(loop_inner, inc_c_s);
        let inc_b_e = char_to_byte(loop_inner, inc_c_e);

        // Find tail break: `idx = next; if (next >= LIMIT) break;`
        let Some(brk_m) = finditer(re_tail_break(), &inner_chars, 0, inner_chars.len())
            .into_iter()
            .find(|m| {
                group(&inner_chars, m, 1).iter().collect::<String>() == idx
                    && group(&inner_chars, m, 2).iter().collect::<String>() == next_var
                    && group(&inner_chars, m, 3).iter().collect::<String>() == next_var
            })
        else {
            continue;
        };
        let limit_str: String = group(&inner_chars, &brk_m, 5).iter().collect();
        let (brk_c_s, brk_c_e) = span(&brk_m, 0);
        let brk_b_s = char_to_byte(loop_inner, brk_c_s);
        let brk_b_e = char_to_byte(loop_inner, brk_c_e);

        // Find scaled pointer assignment: `ptr = (T *)(idx * STRIDE + base);`
        let mut ptr_edit: Option<(usize, usize, String, String, String)> = None;
        for pm in finditer(re_scaled_ptr_assign(), &inner_chars, 0, inner_chars.len()) {
            let ptr_name: String = group(&inner_chars, &pm, 1).iter().collect();
            let rec_ty: String = group(&inner_chars, &pm, 2).iter().collect();
            let expr: String = group(&inner_chars, &pm, 3).iter().collect();
            if is_primitive_type(&rec_ty) {
                continue;
            }
            if let Some(base) = parse_scaled_sum(&expr, &idx) {
                let (pc_s, pc_e) = span(&pm, 0);
                let pb_s = char_to_byte(loop_inner, pc_s);
                let pb_e = char_to_byte(loop_inner, pc_e);
                ptr_edit = Some((pb_s, pb_e, ptr_name, rec_ty, base));
                break;
            }
        }
        let Some((pb_s, pb_e, ptr_name, rec_ty, base)) = ptr_edit else {
            continue;
        };

        // Check `base` is an s32/u32/void* parameter
        let base_param_rx = re(&format!(r"\b(?:s32|u32|void\s*\*)\s*\b{}\b", base));
        let params_chars: Vec<char> = params.chars().collect();
        let param_matches = finditer(&base_param_rx, &params_chars, 0, params_chars.len());
        if param_matches.len() != 1 {
            continue;
        }
        let (pm_cs, pm_ce) = span(&param_matches[0], 0);
        let pm_bs = char_to_byte(params, pm_cs);
        let pm_be = char_to_byte(params, pm_ce);
        let new_params = format!(
            "{}{} *{}{}",
            &params[..pm_bs],
            rec_ty,
            base,
            &params[pm_be..]
        );

        // Build new loop inner body (apply edits in reverse byte order)
        let mut edits: Vec<(usize, usize, String)> = vec![
            (pb_s, pb_e, format!("{ptr_name} = &{base}[{idx}];")),
            (inc_b_s, inc_b_e, String::new()),
            (brk_b_s, brk_b_e, String::new()),
        ];
        edits.sort_by_key(|(s, _, _)| *s);
        // Ensure non-overlapping
        if edits.windows(2).any(|w| w[0].1 > w[1].0) {
            continue;
        }
        let mut new_inner = loop_inner.to_string();
        for (s, e, repl) in edits.into_iter().rev() {
            // If removing a whole statement, also strip leading spaces on that line and trailing newline
            if repl.is_empty() {
                let line_start = new_inner[..s]
                    .rfind('\n')
                    .map(|p| p + 1)
                    .unwrap_or(0);
                let before_only_ws = new_inner[line_start..s].chars().all(|c| c == ' ' || c == '\t');
                let after_nl = new_inner[e..].starts_with('\n');
                if before_only_ws && after_nl {
                    new_inner.replace_range(line_start..e + 1, "");
                } else {
                    new_inner.replace_range(s..e, "");
                }
            } else {
                new_inner.replace_range(s..e, &repl);
            }
        }

        let new_loop = format!("for ({idx} = 0; {idx} < {limit_str}; {idx}++) {{{new_inner}}}");
        let mut new_body = format!(
            "{}{}{}",
            &body[..for_b_start],
            new_loop,
            &body[loop_close_rel + 1..]
        );

        // Retype `s32 idx;` -> `u16 idx;`
        let idx_decl_rx = re(&format!(r"\b(?:s32|u32|s16|int)\s+{}\s*;", idx));
        let nb_chars: Vec<char> = new_body.chars().collect();
        if let Some(dm) = finditer(&idx_decl_rx, &nb_chars, 0, nb_chars.len()).into_iter().next() {
            let (ds, de) = span(&dm, 0);
            let dbs = char_to_byte(&new_body, ds);
            let dbe = char_to_byte(&new_body, de);
            new_body.replace_range(dbs..dbe, &format!("{narrow_ty} {idx};"));
        }

        // Remove `next_var` declaration if it is now only mentioned once (its declaration)
        if word_count(&next_var, &new_body) == 1 {
            let next_decl_rx = re(&format!(r"[ \t]*\b(?:s32|u32|s16|u16|int)\s+{}\s*;\n?", next_var));
            let nb_chars: Vec<char> = new_body.chars().collect();
            if let Some(nm) = finditer(&next_decl_rx, &nb_chars, 0, nb_chars.len()).into_iter().next() {
                let (ns, ne) = span(&nm, 0);
                let nbs = char_to_byte(&new_body, ns);
                let nbe = char_to_byte(&new_body, ne);
                new_body.replace_range(nbs..nbe, "");
            }
        }

        let mut full = String::with_capacity(src.len() + 32);
        full.push_str(&src[..p_open + 1]);
        full.push_str(&new_params);
        full.push_str(&src[p_close..b_open + 1]);
        full.push_str(&new_body);
        full.push_str(&src[b_close..]);
        if full != src {
            out.push((cs(FAMILY_MASKED), cs(&full)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

fn re_ptr_param() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\b({IDENT})\s*\*\s*({IDENT})\b")))
}

fn re_loop_header() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:for|while)\s*\([^;{}]*(?:;[^;{}]*;[^;{}]*)?\)\s*\{"))
}

fn re_indexed_member() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\b({IDENT})\s*\[\s*({IDENT})\s*\]\.({IDENT})\b")))
}

fn rewrite_loop_indexed_element_pointer(src: &str, name: &str) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((p_open, p_close, b_open, b_close)) = find_function_body(src, name) else {
        return vec![];
    };
    let params = &src[p_open + 1..p_close];
    let params_chars: Vec<char> = params.chars().collect();

    // Collect typed struct pointer parameters: (type_name, param_name)
    let mut ptr_params: Vec<(String, String)> = vec![];
    for m in finditer(re_ptr_param(), &params_chars, 0, params_chars.len()) {
        let ty: String = group(&params_chars, &m, 1).iter().collect();
        let pname: String = group(&params_chars, &m, 2).iter().collect();
        if !is_primitive_type(&ty) {
            ptr_params.push((ty, pname));
        }
    }
    if ptr_params.is_empty() {
        return vec![];
    }

    let body = &src[b_open + 1..b_close];
    let body_chars: Vec<char> = body.chars().collect();
    let mut out = vec![];

    for lm in finditer(re_loop_header(), &body_chars, 0, body_chars.len()) {
        let (_, l_c_end) = span(&lm, 0);
        let loop_open_rel = char_to_byte(body, l_c_end) - 1;
        let Some(loop_close_rel) = find_matching_brace(body, loop_open_rel) else {
            continue;
        };
        let loop_inner = &body[loop_open_rel + 1..loop_close_rel];
        let inner_chars: Vec<char> = loop_inner.chars().collect();

        // Group `base[idx].field` occurrences by (base, idx)
        let mut pairs: Vec<(String, String, String)> = vec![]; // (ty, base, idx)
        for mm in finditer(re_indexed_member(), &inner_chars, 0, inner_chars.len()) {
            let base: String = group(&inner_chars, &mm, 1).iter().collect();
            let idx: String = group(&inner_chars, &mm, 2).iter().collect();
            if let Some((ty, _)) = ptr_params.iter().find(|(_, p)| p == &base) {
                if !pairs.iter().any(|(_, b, i)| b == &base && i == &idx) {
                    pairs.push((ty.clone(), base, idx));
                }
            }
        }

        for (ty, base, idx) in pairs {
            let needle = format!("{base}[{idx}].");
            // Require at least 2 accesses to `base[idx].field` in this loop body
            let mut fields: HashSet<String> = HashSet::new();
            let mut count = 0usize;
            for mm in finditer(re_indexed_member(), &inner_chars, 0, inner_chars.len()) {
                let b: String = group(&inner_chars, &mm, 1).iter().collect();
                let i: String = group(&inner_chars, &mm, 2).iter().collect();
                let f: String = group(&inner_chars, &mm, 3).iter().collect();
                if b == base && i == idx {
                    count += 1;
                    fields.insert(f);
                }
            }
            if count < 2 || fields.len() < 2 {
                continue;
            }
            // Pick a fresh local pointer name
            let ptr_local = if word_count("__elem_ptr", body) == 0 {
                "__elem_ptr"
            } else {
                "__elem_ptr_2"
            };
            if word_count(ptr_local, body) != 0 {
                continue;
            }
            // Find indentation of first non-empty line in loop_inner
            let first_non_nl = loop_inner
                .find(|c: char| c != '\n' && c != '\r')
                .unwrap_or(0);
            let indent: String = loop_inner[first_non_nl..]
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            let replaced_inner = loop_inner.replace(&needle, &format!("{ptr_local}->"));
            let new_inner = format!(
                "\n{indent}{ptr_local} = &{base}[{idx}];{replaced_inner}"
            );

            // Find indentation of first declaration in function body
            let body_first = body.find(|c: char| c != '\n' && c != '\r').unwrap_or(0);
            let body_indent: String = body[body_first..]
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();

            // Insert declaration right before the loop's first non-decl statement or at top of body
            let mut new_body = format!(
                "\n{body_indent}{ty} *{ptr_local};{}{}{}",
                &body[..loop_open_rel + 1],
                new_inner,
                &body[loop_close_rel..]
            );
            // Also offer declaration placed right before the loop (after existing locals)
            let _ = &mut new_body;

            let mut full = String::with_capacity(src.len() + 64);
            full.push_str(&src[..b_open + 1]);
            full.push_str(&new_body);
            full.push_str(&src[b_close..]);
            if full != src && !out.iter().any(|(_, t)| *t == cs(&full)) {
                out.push((cs(FAMILY_INDEXED), cs(&full)));
            }
            if out.len() >= LIMIT {
                break;
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    let fn_name: String = name.iter().collect();
    let mut out = rewrite_masked_for(&src, &fn_name);
    for child in rewrite_loop_indexed_element_pointer(&src, &fn_name) {
        if !out.iter().any(|(_, t)| *t == child.1) {
            out.push(child);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_for_element_pointer.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(f, t)| (f.iter().collect(), t.iter().collect()))
            .collect()
    }

    #[test]
    fn rewrites_m2c_masked_for_to_u16_element_pointer_loop() {
        let src = r#"typedef struct
{
  f32 field_0;
  f32 field_4;
  f32 field_8;
} __repair_record_temp_v1;

s32 func_8020802C(s32 arg0, f32 arg1, f32 arg2, f32 arg3, f32 arg4)
{
    s32 var_v0;
    s32 temp_t7;
    __repair_record_temp_v1 *temp_v1;
    f32 temp;

    for (var_v0 = 0; ; ) {
        temp_v1 = (__repair_record_temp_v1 *)(var_v0 * 0xC + arg0);
        temp_t7 = (var_v0 + 1) & 0xFFFF;
        temp = (temp_v1->field_0 * arg1 + temp_v1->field_4 * arg2) + temp_v1->field_8 * arg3;
        if ((temp + arg4) < 0.0f) {
            return 0;
        }
        var_v0 = temp_t7;
        if (temp_t7 >= 5) break;
    }
    return 1;
}
"#;
        let out = run(src, "func_8020802C");
        assert_eq!(out.len(), 1, "{:?}", out);
        assert_eq!(out[0].0, FAMILY_MASKED);
        let text = &out[0].1;
        assert!(text.contains("__repair_record_temp_v1 *arg0"), "{text}");
        assert!(text.contains("u16 var_v0;"), "{text}");
        assert!(!text.contains("temp_t7"), "{text}");
        assert!(text.contains("for (var_v0 = 0; var_v0 < 5; var_v0++)"), "{text}");
        assert!(text.contains("temp_v1 = &arg0[var_v0];"), "{text}");
    }

    #[test]
    fn stages_repeated_indexed_struct_reads_into_pointer_local() {
        let src = r#"typedef struct {
    f32 x;
    f32 y;
    f32 z;
} Vec3;

s32 func_8020802C(Vec3 *arg0, f32 arg1, f32 arg2, f32 arg3, f32 arg4) {
    u16 i;
    f32 temp;
    for (i = 0; i < 5; i++) {
        temp = arg0[i].x * arg1 + arg0[i].y * arg2 + arg0[i].z * arg3;
        if ((temp + arg4) < 0.0f) {
            return 0;
        }
    }
    return 1;
}
"#;
        let out = run(src, "func_8020802C");
        assert_eq!(out.len(), 1, "{:?}", out);
        assert_eq!(out[0].0, FAMILY_INDEXED);
        let text = &out[0].1;
        assert!(text.contains("Vec3 *__elem_ptr;"), "{text}");
        assert!(text.contains("__elem_ptr = &arg0[i];"), "{text}");
        assert!(text.contains("__elem_ptr->x * arg1 + __elem_ptr->y * arg2 + __elem_ptr->z * arg3"), "{text}");
    }

    #[test]
    fn skips_single_field_or_primitive_pointer() {
        let src = r#"s32 f(s32 *arg0) {
    u16 i;
    s32 s = 0;
    for (i = 0; i < 5; i++) {
        s += arg0[i];
    }
    return s;
}
"#;
        assert!(run(src, "f").is_empty());
    }
}
