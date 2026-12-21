//! Rust-only repair: recover typed `u8`-indexed struct-array `for` loops from m2c's
//! masked `s32` (`(v + 1) & 0xFF`) strided `M2C_FIELD` loops off a base pointer.
//!
//! Under IDO (`ido-5.3` and `ido-7.1` `-O2`), a `u8` loop counter indexing a struct array
//! (`arg0->arr[i].prev = &arg0->arr[i - 1]`, `arg0->arr[i].next = &arg0->arr[i + 1]`,
//! `arg0->arr[i].field = const`) compiles with `andi 0xFF` and `multu` by the struct stride.
//! m2c decompiles those loops with `s32` counters, explicit `(v + 1) & 0xFF` masks, duplicated
//! shadow counters, factored `((v * K) << sh)` strides, and raw `M2C_FIELD(arg0 + ..., T *, OFF)`
//! offsets, which prevents IDO from matching the loop structure and register allocation.
//!
//! This module recognizes functions consisting of masked `u8` strided `M2C_FIELD` loops and
//! direct `M2C_FIELD` stores off a single base pointer, infers the embedded record array's
//! base offset, stride, count, element struct, and outer struct layout, and emits a clean
//! typed `for (i = start; i < limit; i++)` candidate.
//!
//! Case: `aero-fighters-assaul` `func_80302C60` (58 insns): 400 -> 190 under `ido-7.1 -O2`
//! and 400 -> 0 (byte-identical) under `ido-5.3 -O2`.

use super::aero_text::text;
use super::csource::find;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, HashMap, HashSet};

const FAMILY: &str = "ido_u8_strided_record_loops";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 87,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn parse_usize(s: &str) -> Option<usize> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<usize>().ok()
    }
}

fn type_size(ty: &str) -> Option<usize> {
    let t = ty.trim();
    if t.ends_with('*') {
        return Some(4);
    }
    match t {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" | "short" => Some(2),
        "s32" | "u32" | "f32" | "int" | "unsigned" | "float" | "M2C_UNK" | "M2C_UNK32" => Some(4),
        "s64" | "u64" | "f64" | "double" => Some(8),
        _ => None,
    }
}

fn normalize_field_type(base_ty: &str, stars: usize) -> Option<String> {
    if stars > 1 {
        return Some("void *".to_string());
    }
    let t = base_ty.trim();
    match t {
        "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "f32" | "s64" | "u64" | "f64" => {
            Some(t.to_string())
        }
        "char" => Some("s8".to_string()),
        "short" => Some("s16".to_string()),
        "int" | "M2C_UNK" | "M2C_UNK32" => Some("s32".to_string()),
        "unsigned" => Some("u32".to_string()),
        "float" => Some("f32".to_string()),
        "double" => Some("f64".to_string()),
        _ => None,
    }
}

fn strip_do_while_zero_fences(src: &str) -> String {
    let mut s = src.to_string();
    loop {
        let mut changed = false;
        let mut search_from = 0usize;
        while let Some(rel_pos) = s[search_from..].find("do {") {
            let do_pos = search_from + rel_pos;
            let open_brace = do_pos + 3;
            if let Some(cb) = find_matching_brace(&s, open_brace) {
                let after = &s[cb + 1..];
                let trimmed = after.trim_start();
                let ws_len = after.len() - trimmed.len();
                if let Some(rest) = trimmed.strip_prefix("while") {
                    let rest_t = rest.trim_start();
                    if let Some(after_cond) = rest_t
                        .strip_prefix("(0);")
                        .or_else(|| rest_t.strip_prefix("( 0 );"))
                    {
                        let end_pos = cb + 1 + ws_len + (trimmed.len() - after_cond.len());
                        let inner = &s[open_brace + 1..cb];
                        s = format!("{}{}{}", &s[..do_pos], inner.trim(), &s[end_pos..]);
                        changed = true;
                        break;
                    }
                }
            }
            search_from = do_pos + 4;
        }
        if !changed {
            break;
        }
    }
    s
}

fn find_matching_brace(s: &str, open_idx: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.get(open_idx) != Some(&b'{') {
        return None;
    }
    let mut depth = 0i32;
    for (i, &b) in bytes.iter().enumerate().skip(open_idx) {
        if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn split_simple_stmts(s: &str) -> Vec<String> {
    // Flatten bare `{ ... }` blocks (non-loop) into semicolon-separated statements.
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut paren = 0i32;
    for ch in s.chars() {
        match ch {
            '(' => {
                paren += 1;
                cur.push(ch);
            }
            ')' => {
                paren -= 1;
                cur.push(ch);
            }
            '{' | '}' if paren == 0 => {
                let t = cur.trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
                cur.clear();
            }
            ';' if paren == 0 => {
                let t = cur.trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    let t = cur.trim();
    if !t.is_empty() {
        out.push(t.to_string());
    }
    out
}

#[derive(Clone, Debug)]
enum DirectRhs {
    BaseAddr(usize),
    Scalar(String),
}

#[derive(Clone, Debug)]
enum LoopRhs {
    AdjPtr { stride: usize, addr_off: usize },
    Scalar(String),
}

#[derive(Clone, Debug)]
struct LoopStore {
    off: usize,
    ty: String,
    rhs: LoopRhs,
}

#[derive(Clone, Debug)]
enum TopStmt {
    DirectStore {
        off: usize,
        ty: String,
        rhs: DirectRhs,
    },
    U8Loop {
        start: usize,
        limit: usize,
        stride: usize,
        stores: Vec<LoopStore>,
    },
}

fn is_decl_stmt(stmt: &str) -> bool {
    let t = stmt.trim();
    if t.contains('=') || t.contains('(') || t.contains(')') {
        return false;
    }
    let decl_re = re(&format!(
        r"^(?:register\s+)?(?:const\s+)?(?:unsigned\s+|signed\s+)?(?:struct\s+)?{IDENT}\s+\**\s*{IDENT}(?:\s*\[\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*\])?$"
    ));
    let chars = cs(t);
    !finditer(&decl_re, &chars, 0, chars.len()).is_empty()
}

fn is_scalar_literal(s: &str) -> bool {
    let t = s.trim();
    let lit_re = re(r"^-?(?:0[xX][0-9A-Fa-f]+[uUlL]*|\d+(?:\.\d+)?[fFuUlL]*)$");
    let chars = cs(t);
    !finditer(&lit_re, &chars, 0, chars.len()).is_empty()
}

fn parse_m2c_field_store(stmt: &str) -> Option<(String, String, usize, String)> {
    // Matches `M2C_FIELD(BASE, TY *..., OFF) = RHS`
    let pat = re(&format!(
        r"^M2C_FIELD\(\s*(.+?)\s*,\s*({IDENT})\s*(\*+)\s*,\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\)\s*=\s*(.+)$"
    ));
    let chars = cs(stmt.trim());
    let hits = finditer(&pat, &chars, 0, chars.len());
    let hit = hits.first()?;
    let base_expr = to_string(group(&chars, hit, 1)).trim().to_string();
    let ty_base = to_string(group(&chars, hit, 2));
    let stars = to_string(group(&chars, hit, 3)).len();
    let off = parse_usize(&to_string(group(&chars, hit, 4)))?;
    let rhs = to_string(group(&chars, hit, 5)).trim().to_string();
    let ty = normalize_field_type(&ty_base, stars)?;
    Some((base_expr, ty, off, rhs))
}

fn strip_outer_parens(s: &str) -> &str {
    let mut t = s.trim();
    while t.starts_with('(') && t.ends_with(')') {
        let inner = &t[1..t.len() - 1];
        let mut depth = 0i32;
        let mut balanced = true;
        for ch in inner.chars() {
            if ch == '(' {
                depth += 1;
            } else if ch == ')' {
                depth -= 1;
                if depth < 0 {
                    balanced = false;
                    break;
                }
            }
        }
        if balanced && depth == 0 {
            t = inner.trim();
        } else {
            break;
        }
    }
    t
}

fn parse_base_plus_const(expr: &str, base_var: &str) -> Option<usize> {
    // Accepts `(s32) (arg0 + 0x2900)`, `arg0 + 0x2024`, `(void *)(arg0 + 0x2024)`
    let mut t = expr.trim();
    let cast_re = re(&format!(r"^\(\s*{IDENT}\s*\*?\s*\)\s*(.+)$"));
    let chars = cs(t);
    if let Some(hit) = finditer(&cast_re, &chars, 0, chars.len()).first() {
        let rest = to_string(group(&chars, hit, 1));
        return parse_base_plus_const(&rest, base_var);
    }
    t = strip_outer_parens(t);
    let pat = re(&format!(
        r"^{base_var}\s*\+\s*(0[xX][0-9A-Fa-f]+|\d+)$"
    ));
    let c2 = cs(t);
    let hit = finditer(&pat, &c2, 0, c2.len()).into_iter().next()?;
    parse_usize(&to_string(group(&c2, &hit, 1)))
}

fn parse_loop_body(
    body_str: &str,
    cond_str: &str,
    base_var: &str,
    init_vals: &HashMap<String, usize>,
) -> Option<TopStmt> {
    let stmts = split_simple_stmts(body_str);
    if stmts.is_empty() {
        return None;
    }

    let mut stride_temps: HashMap<String, (String, usize)> = HashMap::new();
    let mut elem_ptr_temps: HashMap<String, (String, usize)> = HashMap::new();
    let mut adj_ptr_temps: HashMap<String, (String, usize, usize)> = HashMap::new();
    let mut cond_vars: HashMap<String, (String, usize)> = HashMap::new();
    let mut aliases: HashMap<String, String> = HashMap::new();
    let mut step_src: Option<String> = None;
    let mut step_dst: Option<String> = None;
    let mut stores: Vec<LoopStore> = Vec::new();
    let mut loop_stride: Option<usize> = None;

    let pat_adj = re(&format!(
        r"^({IDENT})\s*=\s*(?:\(\s*{IDENT}\s*=\s*)?{base_var}\s*\+\s*\(\s*({IDENT})\s*\*\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\)\s*\+\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\)?$"
    ));
    let pat_mul_shift = re(&format!(
        r"^({IDENT})\s*=\s*\(\s*\(\s*({IDENT})\s*\*\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\)\s*<<\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\)$"
    ));
    let pat_mul = re(&format!(
        r"^({IDENT})\s*=\s*\(?({IDENT})\s*\*\s*(0[xX][0-9A-Fa-f]+|\d+)\)?$"
    ));
    let pat_elem_ptr = re(&format!(r"^({IDENT})\s*=\s*{base_var}\s*\+\s*({IDENT})$"));
    let pat_mask_inc = re(&format!(
        r"^({IDENT})\s*=\s*\(\s*({IDENT})\s*\+\s*1\s*\)\s*&\s*(?:0xFF|0xff|255)$"
    ));
    let pat_cond_lt = re(&format!(
        r"^({IDENT})\s*=\s*({IDENT})\s*<\s*(0[xX][0-9A-Fa-f]+|\d+)$"
    ));
    let pat_copy = re(&format!(r"^({IDENT})\s*=\s*({IDENT})$"));

    for stmt in &stmts {
        let c = cs(stmt);
        if let Some((base_expr, ty, off, rhs_str)) = parse_m2c_field_store(stmt) {
            let b = strip_outer_parens(&base_expr);
            let s_here = if let Some(&(_, st)) = elem_ptr_temps.get(b) {
                st
            } else {
                let pat_b = re(&format!(r"^{base_var}\s*\+\s*({IDENT})$"));
                let bc = cs(b);
                let hit = finditer(&pat_b, &bc, 0, bc.len()).into_iter().next()?;
                let tmp = to_string(group(&bc, &hit, 1));
                stride_temps.get(&tmp)?.1
            };
            if let Some(prev) = loop_stride {
                if prev != s_here {
                    return None;
                }
            } else {
                loop_stride = Some(s_here);
            }
            let rhs = if let Some(&(_, st, addr_off)) = adj_ptr_temps.get(rhs_str.trim()) {
                if st != s_here {
                    return None;
                }
                LoopRhs::AdjPtr {
                    stride: st,
                    addr_off,
                }
            } else if is_scalar_literal(&rhs_str) {
                LoopRhs::Scalar(rhs_str)
            } else {
                return None;
            };
            stores.push(LoopStore { off, ty, rhs });
            continue;
        }
        if let Some(hit) = finditer(&pat_adj, &c, 0, c.len()).into_iter().next() {
            let dst = to_string(group(&c, &hit, 1));
            let idx = to_string(group(&c, &hit, 2));
            let st = parse_usize(&to_string(group(&c, &hit, 3)))?;
            let addr = parse_usize(&to_string(group(&c, &hit, 4)))?;
            adj_ptr_temps.insert(dst, (idx, st, addr));
            continue;
        }
        if let Some(hit) = finditer(&pat_mul_shift, &c, 0, c.len()).into_iter().next() {
            let dst = to_string(group(&c, &hit, 1));
            let idx = to_string(group(&c, &hit, 2));
            let k = parse_usize(&to_string(group(&c, &hit, 3)))?;
            let sh = parse_usize(&to_string(group(&c, &hit, 4)))?;
            if sh >= 16 {
                return None;
            }
            stride_temps.insert(dst, (idx, k << sh));
            continue;
        }
        if let Some(hit) = finditer(&pat_mul, &c, 0, c.len()).into_iter().next() {
            let dst = to_string(group(&c, &hit, 1));
            let idx = to_string(group(&c, &hit, 2));
            let st = parse_usize(&to_string(group(&c, &hit, 3)))?;
            stride_temps.insert(dst, (idx, st));
            continue;
        }
        if let Some(hit) = finditer(&pat_elem_ptr, &c, 0, c.len()).into_iter().next() {
            let dst = to_string(group(&c, &hit, 1));
            let st_tmp = to_string(group(&c, &hit, 2));
            let info = stride_temps.get(&st_tmp)?.clone();
            elem_ptr_temps.insert(dst, info);
            continue;
        }
        if let Some(hit) = finditer(&pat_mask_inc, &c, 0, c.len()).into_iter().next() {
            let dst = to_string(group(&c, &hit, 1));
            let src = to_string(group(&c, &hit, 2));
            step_dst = Some(dst);
            step_src = Some(src);
            continue;
        }
        if let Some(hit) = finditer(&pat_cond_lt, &c, 0, c.len()).into_iter().next() {
            let dst = to_string(group(&c, &hit, 1));
            let v = to_string(group(&c, &hit, 2));
            let lim = parse_usize(&to_string(group(&c, &hit, 3)))?;
            cond_vars.insert(dst, (v, lim));
            continue;
        }
        if let Some(hit) = finditer(&pat_copy, &c, 0, c.len()).into_iter().next() {
            let dst = to_string(group(&c, &hit, 1));
            let src = to_string(group(&c, &hit, 2));
            aliases.insert(dst, src);
            continue;
        }
        return None;
    }

    let stride = loop_stride?;
    let step_src = step_src?;
    let _step_dst = step_dst?;
    if stores.is_empty() {
        return None;
    }

    let cond_c = cs(strip_outer_parens(cond_str));
    let pat_c_lt = re(&format!(r"^({IDENT})\s*<\s*(0[xX][0-9A-Fa-f]+|\d+)$"));
    let pat_c_nz = re(&format!(r"^({IDENT})\s*!=\s*0$"));
    let limit = if let Some(hit) = finditer(&pat_c_lt, &cond_c, 0, cond_c.len())
        .into_iter()
        .next()
    {
        parse_usize(&to_string(group(&cond_c, &hit, 2)))?
    } else if let Some(hit) = finditer(&pat_c_nz, &cond_c, 0, cond_c.len())
        .into_iter()
        .next()
    {
        let cv = to_string(group(&cond_c, &hit, 1));
        cond_vars.get(&cv)?.1
    } else {
        return None;
    };

    let start = *init_vals.get(&step_src)?;
    if limit <= start || limit > 255 {
        return None;
    }

    Some(TopStmt::U8Loop {
        start,
        limit,
        stride,
        stores,
    })
}

fn parse_top_level(body: &str, param_name: &str) -> Option<(String, Vec<TopStmt>)> {
    let cleaned = strip_do_while_zero_fences(body);
    let mut pos = 0usize;
    let bytes = cleaned.as_bytes();
    let len = bytes.len();

    let mut base_var = param_name.to_string();
    let mut seen_exec = false;
    let mut init_vals: HashMap<String, usize> = HashMap::new();
    let mut ptr_temps: HashMap<String, usize> = HashMap::new();
    let mut top_stmts: Vec<TopStmt> = Vec::new();

    let pat_init = re(&format!(r"^({IDENT})\s*=\s*(0[xX][0-9A-Fa-f]+|\d+)$"));
    let pat_alias = re(&format!(r"^({IDENT})\s*=\s*{param_name}$"));
    let pat_ptr_tmp_lhs = re(&format!(r"^({IDENT})\s*=\s*(.+)$"));
    let pat_label_head = re(&format!(r"^({IDENT})\s*:\s*\{{"));
    let pat_if_goto = re(&format!(
        r"^if\s*\(([^)]+)\)\s*\{{\s*goto\s+({IDENT})\s*;\s*\}}"
    ));
    let pat_while = re(r"^while\s*\(([^)]+)\)\s*;");

    while pos < len {
        while pos < len && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= len {
            break;
        }
        let rest = &cleaned[pos..];

        // 1) `do { ... } while (COND);`
        if let Some(after_do) = rest.strip_prefix("do") {
            let after_ws = after_do.trim_start();
            if after_ws.starts_with('{') {
                let brace_off = rest.len() - after_ws.len();
                let open_idx = pos + brace_off;
                let close_idx = find_matching_brace(&cleaned, open_idx)?;
                let after_brace = cleaned[close_idx + 1..].trim_start();
                let ac = cs(after_brace);
                let hit = finditer(&pat_while, &ac, 0, ac.len()).into_iter().next()?;
                let cond = to_string(group(&ac, &hit, 1));
                let while_len = hit[1]?;
                let loop_body = &cleaned[open_idx + 1..close_idx];
                let parsed = parse_loop_body(loop_body, &cond, &base_var, &init_vals)?;
                top_stmts.push(parsed);
                seen_exec = true;
                let ws_between = cleaned[close_idx + 1..].len() - after_brace.len();
                pos = close_idx + 1 + ws_between + while_len;
                continue;
            }
        }

        // 2) `label: { ... } if (COND) { goto label; }`
        let rc = cs(rest);
        if let Some(hit) = finditer(&pat_label_head, &rc, 0, rc.len()).into_iter().next() {
            let label = to_string(group(&rc, &hit, 1));
            let open_idx = pos + hit[1]? - 1;
            let close_idx = find_matching_brace(&cleaned, open_idx)?;
            let after_brace = cleaned[close_idx + 1..].trim_start();
            let ac = cs(after_brace);
            let if_hit = finditer(&pat_if_goto, &ac, 0, ac.len()).into_iter().next()?;
            let cond = to_string(group(&ac, &if_hit, 1));
            let goto_lbl = to_string(group(&ac, &if_hit, 2));
            if goto_lbl != label {
                return None;
            }
            let loop_body = &cleaned[open_idx + 1..close_idx];
            let parsed = parse_loop_body(loop_body, &cond, &base_var, &init_vals)?;
            top_stmts.push(parsed);
            seen_exec = true;
            let ws_between = cleaned[close_idx + 1..].len() - after_brace.len();
            pos = close_idx + 1 + ws_between + if_hit[1]?;
            continue;
        }

        // 3) Simple statement ending at `;`
        let semi = rest.find(';')?;
        let stmt = rest[..semi].trim();
        pos += semi + 1;
        if stmt.is_empty() {
            continue;
        }

        if !seen_exec && is_decl_stmt(stmt) {
            continue;
        }

        let sc = cs(stmt);
        if !seen_exec {
            if let Some(hit) = finditer(&pat_alias, &sc, 0, sc.len()).into_iter().next() {
                base_var = to_string(group(&sc, &hit, 1));
                seen_exec = true;
                continue;
            }
        }

        seen_exec = true;

        if let Some((base_expr, ty, off, rhs_str)) = parse_m2c_field_store(stmt) {
            if strip_outer_parens(&base_expr) != base_var {
                return None;
            }
            let rhs = if let Some(&addr) = ptr_temps.get(rhs_str.trim()) {
                DirectRhs::BaseAddr(addr)
            } else if let Some(addr) = parse_base_plus_const(&rhs_str, &base_var) {
                DirectRhs::BaseAddr(addr)
            } else if is_scalar_literal(&rhs_str) {
                DirectRhs::Scalar(rhs_str)
            } else {
                return None;
            };
            top_stmts.push(TopStmt::DirectStore { off, ty, rhs });
            continue;
        }

        if let Some(hit) = finditer(&pat_init, &sc, 0, sc.len()).into_iter().next() {
            let var = to_string(group(&sc, &hit, 1));
            let val = parse_usize(&to_string(group(&sc, &hit, 2)))?;
            init_vals.insert(var, val);
            continue;
        }

        if let Some(hit) = finditer(&pat_ptr_tmp_lhs, &sc, 0, sc.len())
            .into_iter()
            .next()
        {
            let var = to_string(group(&sc, &hit, 1));
            let rhs = to_string(group(&sc, &hit, 2));
            if let Some(addr) = parse_base_plus_const(&rhs, &base_var) {
                ptr_temps.insert(var, addr);
                continue;
            }
        }

        return None;
    }

    Some((base_var, top_stmts))
}

fn infer_array_base(stmts: &[TopStmt], stride: usize) -> Option<usize> {
    let mut loop_offs: Vec<usize> = Vec::new();
    let mut adj_offs: Vec<usize> = Vec::new();
    let mut candidates: Vec<usize> = Vec::new();

    for st in stmts {
        match st {
            TopStmt::U8Loop { stores, .. } => {
                for s in stores {
                    loop_offs.push(s.off);
                    if let LoopRhs::AdjPtr { addr_off, .. } = s.rhs {
                        adj_offs.push(addr_off);
                        candidates.push(addr_off + stride);
                        if addr_off >= stride {
                            candidates.push(addr_off - stride);
                        }
                    }
                }
            }
            TopStmt::DirectStore {
                rhs: DirectRhs::BaseAddr(addr),
                ..
            } => {
                candidates.push(*addr);
            }
            _ => {}
        }
    }

    if loop_offs.is_empty() {
        return None;
    }
    if let Some(&min_off) = loop_offs.iter().min() {
        candidates.push(min_off);
    }

    candidates.sort_unstable();
    candidates.dedup();

    for cand in candidates {
        let all_fields_fit = loop_offs
            .iter()
            .all(|&o| o >= cand && o < cand + stride);
        if !all_fields_fit {
            continue;
        }
        let all_adj_align = adj_offs.iter().all(|&a| {
            let diff = a as isize - cand as isize;
            diff % (stride as isize) == 0 && (diff / (stride as isize)).abs() <= 4
        });
        if all_adj_align {
            return Some(cand);
        }
    }
    None
}

fn build_struct_body(
    fields: &BTreeMap<usize, (String, usize)>,
    total_size: Option<usize>,
    rec_type_name: Option<(&str, usize, usize)>,
) -> Option<String> {
    let mut out = String::new();
    let mut cursor = 0usize;

    // Collect items: (offset, size, decl_line)
    let mut items: Vec<(usize, usize, String)> = Vec::new();
    if let Some((rec_name, arr_base, arr_count)) = rec_type_name {
        let rec_sz = total_size?; // passed as stride for outer struct
        items.push((
            arr_base,
            arr_count * rec_sz,
            format!("    {rec_name} arr[{arr_count}];"),
        ));
    }
    for (&off, (ty, sz)) in fields {
        let sep = if ty.ends_with('*') { "" } else { " " };
        items.push((off, *sz, format!("    {ty}{sep}f_{off:X};")));
    }
    items.sort_by_key(|x| x.0);

    for (off, sz, line) in items {
        if off < cursor {
            return None;
        }
        if off > cursor {
            out.push_str(&format!("    u8 pad_{cursor:X}[0x{:X}];\n", off - cursor));
        }
        out.push_str(&line);
        out.push('\n');
        cursor = off + sz;
    }

    if rec_type_name.is_none() {
        if let Some(sz) = total_size {
            if cursor > sz {
                return None;
            }
            if cursor < sz {
                out.push_str(&format!("    u8 pad_{cursor:X}[0x{:X}];\n", sz - cursor));
            }
        }
    }

    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(v) = view(source, name) else {
        return vec![];
    };
    let Some((fn_start, _)) = find(source, name) else {
        return vec![];
    };
    let src_str = to_string(source);
    let open_byte = source[..v.opening].iter().map(|c| c.len_utf8()).sum::<usize>();
    let Some(close_byte) = find_matching_brace(&src_str, open_byte) else {
        return vec![];
    };
    let fn_end = src_str[..close_byte + 1].chars().count();
    let header_str = to_string(&source[fn_start..v.opening]);
    let body_str = src_str[open_byte + 1..close_byte].to_string();

    // Parse single-parameter function signature: `RET NAME(PARAM_TYPE PARAM_NAME)`
    let fn_name_str = to_string(name);
    let sig_re = re(&format!(
        r"^(.+?)\b{fn_name_str}\s*\(\s*([^,()]+?)\s*\)\s*$"
    ));
    let hc = cs(header_str.trim());
    let Some(sig_hit) = finditer(&sig_re, &hc, 0, hc.len()).into_iter().next() else {
        return vec![];
    };
    let ret_ty = to_string(group(&hc, &sig_hit, 1)).trim().to_string();
    let param_decl = to_string(group(&hc, &sig_hit, 2)).trim().to_string();
    let param_re = re(&format!(r"({IDENT})\s*$"));
    let pc = cs(&param_decl);
    let Some(phit) = finditer(&param_re, &pc, 0, pc.len()).into_iter().next() else {
        return vec![];
    };
    let param_name = to_string(group(&pc, &phit, 1));

    let Some((base_var, top_stmts)) = parse_top_level(&body_str, &param_name) else {
        return vec![];
    };

    // Must have at least one masked u8 strided loop and all loops must share one stride.
    let mut stride_opt: Option<usize> = None;
    let mut max_limit = 0usize;
    let mut loop_count = 0usize;
    for st in &top_stmts {
        if let TopStmt::U8Loop { stride, limit, .. } = st {
            loop_count += 1;
            if *limit > max_limit {
                max_limit = *limit;
            }
            if let Some(prev) = stride_opt {
                if prev != *stride {
                    return vec![];
                }
            } else {
                stride_opt = Some(*stride);
            }
        }
    }
    if loop_count == 0 || max_limit == 0 {
        return vec![];
    }
    let stride = stride_opt.unwrap();
    let Some(arr_base) = infer_array_base(&top_stmts, stride) else {
        return vec![];
    };
    let arr_end = arr_base + max_limit * stride;

    let rec_name = "__repair_u8_rec";
    let mgr_name = "__repair_u8_mgr";
    let rec_ptr_ty = format!("struct {rec_name} *");

    let mut rec_fields: BTreeMap<usize, (String, usize)> = BTreeMap::new();
    let mut outer_fields: BTreeMap<usize, (String, usize)> = BTreeMap::new();

    let mut insert_field = |map: &mut BTreeMap<usize, (String, usize)>, off: usize, ty: String| -> bool {
        let Some(sz) = type_size(&ty) else {
            return false;
        };
        if let Some((prev_ty, prev_sz)) = map.get(&off) {
            if *prev_sz != sz {
                return false;
            }
            // Upgrade s32/void* to typed struct pointer if another store writes `&arr[k]`.
            if ty == rec_ptr_ty && prev_ty != &rec_ptr_ty {
                map.insert(off, (ty, sz));
            }
        } else {
            map.insert(off, (ty, sz));
        }
        true
    };

    let mut body_lines: Vec<String> = Vec::new();
    body_lines.push("    u8 i;".to_string());
    body_lines.push(String::new());

    for st in &top_stmts {
        match st {
            TopStmt::U8Loop {
                start,
                limit,
                stores,
                ..
            } => {
                body_lines.push(format!("    for (i = {start}; i < {limit}; i++) {{"));
                for s in stores {
                    let f_off = s.off - arr_base;
                    match &s.rhs {
                        LoopRhs::AdjPtr { addr_off, .. } => {
                            let delta = (*addr_off as isize - arr_base as isize) / (stride as isize);
                            if !insert_field(&mut rec_fields, f_off, rec_ptr_ty.clone()) {
                                return vec![];
                            }
                            let idx_expr = if delta == 0 {
                                "i".to_string()
                            } else if delta > 0 {
                                format!("i + {delta}")
                            } else {
                                format!("i - {}", -delta)
                            };
                            body_lines.push(format!(
                                "        {base_var}->arr[i].f_{f_off:X} = &{base_var}->arr[{idx_expr}];"
                            ));
                        }
                        LoopRhs::Scalar(lit) => {
                            if !insert_field(&mut rec_fields, f_off, s.ty.clone()) {
                                return vec![];
                            }
                            body_lines.push(format!(
                                "        {base_var}->arr[i].f_{f_off:X} = {lit};"
                            ));
                        }
                    }
                }
                body_lines.push("    }".to_string());
            }
            TopStmt::DirectStore { off, ty, rhs } => {
                let (rhs_expr, field_ty) = match rhs {
                    DirectRhs::BaseAddr(addr) => {
                        if *addr < arr_base || (*addr - arr_base) % stride != 0 {
                            return vec![];
                        }
                        let k = (*addr - arr_base) / stride;
                        if k >= max_limit {
                            return vec![];
                        }
                        (format!("&{base_var}->arr[{k}]"), rec_ptr_ty.clone())
                    }
                    DirectRhs::Scalar(lit) => (lit.clone(), ty.clone()),
                };

                if *off >= arr_base && *off < arr_end {
                    let k = (*off - arr_base) / stride;
                    let f_off = (*off - arr_base) % stride;
                    if !insert_field(&mut rec_fields, f_off, field_ty) {
                        return vec![];
                    }
                    body_lines.push(format!(
                        "    {base_var}->arr[{k}].f_{f_off:X} = {rhs_expr};"
                    ));
                } else {
                    if !insert_field(&mut outer_fields, *off, field_ty) {
                        return vec![];
                    }
                    body_lines.push(format!("    {base_var}->f_{off:X} = {rhs_expr};"));
                }
            }
        }
    }

    let Some(rec_body) = build_struct_body(&rec_fields, Some(stride), None) else {
        return vec![];
    };
    let Some(mgr_body) =
        build_struct_body(&outer_fields, Some(stride), Some((rec_name, arr_base, max_limit)))
    else {
        return vec![];
    };

    let typedefs = format!(
        "typedef struct {rec_name} {{\n{rec_body}}} {rec_name};\n\ntypedef struct {mgr_name} {{\n{mgr_body}}} {mgr_name};\n\n"
    );
    let new_fn = format!(
        "{typedefs}{ret_ty} {fn_name_str}({mgr_name} *{base_var}) {{\n{}\n}}",
        body_lines.join("\n")
    );

    let mut out_str = String::with_capacity(src_str.len() + new_fn.len());
    out_str.push_str(&to_string(&source[..fn_start]));
    out_str.push_str(&new_fn);
    out_str.push_str(&to_string(&source[fn_end..]));

    let cand = cs(&out_str);
    let mut seen: HashSet<Vec<char>> = HashSet::new();
    let mut out = Vec::new();
    if cand != source && seen.insert(cand.clone()) {
        out.push((cs(FAMILY), cand));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_u8_strided_record_loops.variants" => {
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
    fn recovers_circular_doubly_linked_u8_strided_loops() {
        let src = cs(concat!(
            "void func_test(u8 *arg0_in) {\n",
            "  u8 * arg0;\n",
            "    s32 temp_at;\n",
            "    s32 temp_lo;\n",
            "    s32 temp_lo_2;\n",
            "    s32 temp_lo_3;\n",
            "    s32 temp_t0;\n",
            "    s32 temp_t8;\n",
            "    s32 var_v0;\n",
            "    s32 var_v0_2;\n",
            "    s32 var_v0_3;\n",
            "    s32 var_v1;\n",
            "    s32 var_v1_2;\n",
            "    void *temp_t5;\n",
            "    void *temp_v1;\n",
            "    void *temp_v1_2;\n",
            "    u8 *temp;\n",
            "  arg0 = arg0_in;\n",
            "\n",
            "    var_v1 = 1;\n",
            "    var_v0 = 1;\n",
            "    loop_0: {\n",
            "        temp_t8 = (temp = arg0 + (var_v1 * 0x24) + 0x2000);\n",
            "        temp_lo = ((var_v0 * 9) << 2);\n",
            "        var_v1 = (var_v0 + 1) & 0xFF;\n",
            "        var_v0 = var_v1;\n",
            "        var_v1 = var_v0;\n",
            "        M2C_FIELD((arg0 + temp_lo), s32 *, 0x2044) = temp_t8;\n",
            "    } if (var_v1 < 0x40) { goto loop_0; }\n",
            "    M2C_FIELD(arg0, s32 *, 0x2044) = (s32) (arg0 + 0x2900);\n",
            "    var_v1_2 = 0;\n",
            "    var_v0_2 = 0;\n",
            "    do {\n",
            "        temp_t5 = arg0 + (var_v1_2 * 0x24) + 0x2048;\n",
            "        temp_lo_2 = var_v0_2 * 0x24;\n",
            "        var_v1_2 = (var_v0_2 + 1) & 0xFF;\n",
            "        var_v0_2 = var_v1_2;\n",
            "        var_v1_2 = var_v0_2;\n",
            "        M2C_FIELD((arg0 + temp_lo_2), M2C_UNK **, 0x2040) = temp_t5;\n",
            "    } while (var_v1_2 < 0x3F);\n",
            "    temp_v1 = arg0 + 0x2024;\n",
            "    M2C_FIELD(arg0, M2C_UNK **, 0x291C) = temp_v1;\n",
            "    M2C_FIELD(arg0, M2C_UNK **, 0x2924) = temp_v1;\n",
            "    M2C_FIELD(arg0, M2C_UNK **, 0x2928) = temp_v1;\n",
            "    var_v0_3 = 0;\n",
            "    do {\n",
            "        temp_t0 = (var_v0_3 + 1) & 0xFF;\n",
            "        do { temp_at = temp_t0 < 0x40;\n",
            "        temp_lo_3 = var_v0_3 * 0x24;\n",
            "        var_v0_3 = temp_t0; } while (0);\n",
            "        temp_v1_2 = arg0 + temp_lo_3;\n",
            "        M2C_FIELD(temp_v1_2, s32 *, 0x202C) = 0;\n",
            "        M2C_FIELD(temp_v1_2, f32 *, 0x2030) = 1.0f;\n",
            "        M2C_FIELD(temp_v1_2, f32 *, 0x2034) = 1.0f;\n",
            "        M2C_FIELD(temp_v1_2, s8 *, 0x2038) = 0;\n",
            "    } while (temp_at != 0);\n",
            "    M2C_FIELD(arg0, f32 *, 0x2930) = 0.0f;\n",
            "    M2C_FIELD(arg0, f32 *, 0x292C) = 0.0f;\n",
            "}\n",
        ));
        let res = variants(&src, &cs("func_test"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("typedef struct __repair_u8_rec {"));
        assert!(out.contains("__repair_u8_rec arr[64];"));
        assert!(out.contains("void func_test(__repair_u8_mgr *arg0)"));
        assert!(out.contains("for (i = 1; i < 64; i++)"));
        assert!(out.contains("arg0->arr[i].f_20 = &arg0->arr[i - 1];"));
        assert!(out.contains("arg0->arr[0].f_20 = &arg0->arr[63];"));
        assert!(out.contains("for (i = 0; i < 63; i++)"));
        assert!(out.contains("arg0->arr[i].f_1C = &arg0->arr[i + 1];"));
        assert!(out.contains("arg0->arr[63].f_1C = &arg0->arr[0];"));
        assert!(out.contains("arg0->f_2924 = &arg0->arr[0];"));
        assert!(out.contains("for (i = 0; i < 64; i++)"));
        assert!(out.contains("arg0->arr[i].f_C = 1.0f;"));
        assert!(out.contains("arg0->f_2930 = 0.0f;"));
    }

    #[test]
    fn skips_function_with_unrecognized_call() {
        let src = cs(concat!(
            "void func_skip(u8 *arg0) {\n",
            "    s32 i = 0;\n",
            "    do {\n",
            "        helper(arg0);\n",
            "        i = (i + 1) & 0xFF;\n",
            "    } while (i < 16);\n",
            "}\n",
        ));
        let res = variants(&src, &cs("func_skip"));
        assert!(res.is_empty());
    }
}
