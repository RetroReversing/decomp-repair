//! lftr_pointer_loop_to_index: recover an integer index loop from a strength-reduced / LFTR-lowered pointer loop over a
//! hex-addressed global array (`D_XXXXXXXX`).
//!
//! IDO `-O2` uopt runs linear function test replacement (LFTR) on `for`/`do` loops over global arrays `D_BASE[i]`, turning
//! `i < N` into `ptr != &D_END`, `i < M` into `(u32)ptr < (u32)&D_LIM`, `i == sel` into `ptr == &D_BASE + sel` (emitting a
//! separate `sll`+`addu` bound per comparison because LFTR runs after CSE), and `arg->arr[i]` into a lockstep byte-offset
//! counter `off += stride`. When m2c or a manual draft writes that lowered pointer loop directly, IDO CSEs duplicate
//! `&D_BASE + sel` locals into one register (shrinking the frame by 8 bytes and losing `$fp`), trapping local edits.
//! Rewriting the loop back to `i = 0; do { ... D_BASE[i] ... i == sel ... i < M ... i++; } while (i < N);` (and widening a
//! narrow `u8`/`u16` compare key `sel` to `s32`) lets IDO's own LFTR emit both bounds and the target's frame/register layout.
//! On `aero-fighters-assaul` `func_802CA4E8` (IDO 7.1 `-O2`), this dropped saved best 367 -> 30 (and 30 -> 0 with the
//! loop-invariant key copy).
use super::csource::find;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "lftr_pointer_loop_to_index";
const LIMIT: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 175,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => chars.all(is_ident_char),
        _ => false,
    }
}

fn elem_size_of(ty: &str) -> Option<u64> {
    match ty.trim() {
        "s32" | "u32" | "f32" | "int" | "unsigned int" => Some(4),
        "s16" | "u16" | "short" | "unsigned short" => Some(2),
        "s8" | "u8" | "char" | "unsigned char" => Some(1),
        _ => None,
    }
}

fn parse_d_addr(sym: &str) -> Option<u64> {
    let hex = sym.strip_prefix("D_")?;
    if hex.len() != 8 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(hex, 16).ok()
}

fn close_delim(s: &str, open_idx: usize, open: u8, close: u8) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0usize;
    for i in open_idx..b.len() {
        if b[i] == open {
            depth += 1;
        } else if b[i] == close {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

fn strip_cast(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if let Some(rest) = t.strip_prefix('(') {
            if let Some(end) = close_delim(t, 0, b'(', b')') {
                let inner = t[1..end - 1].trim();
                let after = t[end..].trim();
                if !after.is_empty()
                    && inner
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '*' || c == ' ')
                {
                    s = after;
                    continue;
                }
            }
            let _ = rest;
        }
        return t;
    }
}

fn parse_sym_addr_expr(expr: &str) -> Option<(&str, u64)> {
    let t = strip_cast(expr).trim();
    let sym = t.strip_prefix('&').unwrap_or(t).trim();
    let addr = parse_d_addr(sym)?;
    Some((sym, addr))
}

/// Match `(T *)&D_BASE + key`, `(T *)((s32)&D_BASE + (key << shift))`, or `(T *)((s32)&D_BASE + key * elem_size)`.
fn parse_var_bound_expr<'a>(expr: &'a str, base_sym: &str, elem_size: u64) -> Option<&'a str> {
    let mut t = strip_cast(expr).trim();
    if t.starts_with('(') && close_delim(t, 0, b'(', b')') == Some(t.len()) {
        t = t[1..t.len() - 1].trim();
    }
    let plus = t.find('+')?;
    let lhs = strip_cast(&t[..plus]).trim();
    let lhs_sym = lhs.strip_prefix('&').unwrap_or(lhs).trim();
    if lhs_sym != base_sym {
        return None;
    }
    let mut rhs = t[plus + 1..].trim();
    while rhs.starts_with('(') && close_delim(rhs, 0, b'(', b')') == Some(rhs.len()) {
        rhs = rhs[1..rhs.len() - 1].trim();
    }
    if is_ident(rhs) {
        return Some(rhs);
    }
    if let Some(sh) = rhs.find("<<") {
        let k = strip_cast(&rhs[..sh]).trim();
        let shift: u32 = rhs[sh + 2..].trim().parse().ok()?;
        if is_ident(k) && (1u64 << shift) == elem_size {
            return Some(k);
        }
    }
    if let Some(mul) = rhs.find('*') {
        let k = strip_cast(&rhs[..mul]).trim();
        let factor: u64 = rhs[mul + 1..].trim().parse().ok()?;
        if is_ident(k) && factor == elem_size {
            return Some(k);
        }
    }
    None
}

fn contains_ident(haystack: &str, ident: &str) -> bool {
    let b = haystack.as_bytes();
    let mut pos = 0;
    while let Some(rel) = haystack[pos..].find(ident) {
        let start = pos + rel;
        let end = start + ident.len();
        let left_ok = start == 0 || !is_ident_char(b[start - 1] as char);
        let right_ok = end == b.len() || !is_ident_char(b[end] as char);
        if left_ok && right_ok {
            return true;
        }
        pos = start + 1;
    }
    false
}

fn replace_ident(haystack: &str, ident: &str, replacement: &str) -> String {
    let b = haystack.as_bytes();
    let mut out = String::with_capacity(haystack.len());
    let mut last = 0;
    let mut pos = 0;
    while let Some(rel) = haystack[pos..].find(ident) {
        let start = pos + rel;
        let end = start + ident.len();
        let left_ok = start == 0 || !is_ident_char(b[start - 1] as char);
        let right_ok = end == b.len() || !is_ident_char(b[end] as char);
        if left_ok && right_ok {
            out.push_str(&haystack[last..start]);
            out.push_str(replacement);
            last = end;
            pos = end;
        } else {
            pos = start + 1;
        }
    }
    out.push_str(&haystack[last..]);
    out
}

fn replace_exact_expr(haystack: &str, needle: &str, replacement: &str) -> String {
    let b = haystack.as_bytes();
    let nb = needle.as_bytes();
    let starts_ident = nb.first().is_some_and(|&c| is_ident_char(c as char));
    let ends_ident = nb.last().is_some_and(|&c| is_ident_char(c as char));
    let mut out = String::with_capacity(haystack.len());
    let mut last = 0;
    let mut pos = 0;
    while let Some(rel) = haystack[pos..].find(needle) {
        let start = pos + rel;
        let end = start + needle.len();
        let left_ok = !starts_ident || start == 0 || !is_ident_char(b[start - 1] as char);
        let right_ok = !ends_ident || end == b.len() || !is_ident_char(b[end] as char);
        if left_ok && right_ok {
            out.push_str(&haystack[last..start]);
            out.push_str(replacement);
            last = end;
            pos = end;
        } else {
            pos = start + 1;
        }
    }
    out.push_str(&haystack[last..]);
    out
}

fn replace_ptr_cmp(body: &str, ptr: &str, bound: &str, idx: &str, target: &str) -> String {
    let mut out = body.to_string();
    for op in ["==", "!=", "<=", ">=", "<", ">"] {
        let patterns = [
            format!("(u32){ptr} {op} (u32){bound}"),
            format!("(u32) {ptr} {op} (u32) {bound}"),
            format!("(s32){ptr} {op} (s32){bound}"),
            format!("{ptr} {op} {bound}"),
        ];
        let repl = format!("{idx} {op} {target}");
        for p in patterns {
            out = replace_exact_expr(&out, &p, &repl);
        }
        let rev_op = match op {
            "<" => ">",
            ">" => "<",
            "<=" => ">=",
            ">=" => "<=",
            other => other,
        };
        let rev_patterns = [
            format!("(u32){bound} {op} (u32){ptr}"),
            format!("(u32) {bound} {op} (u32) {ptr}"),
            format!("{bound} {op} {ptr}"),
        ];
        let rev_repl = format!("{idx} {rev_op} {target}");
        for p in rev_patterns {
            out = replace_exact_expr(&out, &p, &rev_repl);
        }
    }
    out
}

fn count_ident_occurrences(haystack: &str, ident: &str) -> usize {
    let b = haystack.as_bytes();
    let mut count = 0;
    let mut pos = 0;
    while let Some(rel) = haystack[pos..].find(ident) {
        let start = pos + rel;
        let end = start + ident.len();
        let left_ok = start == 0 || !is_ident_char(b[start - 1] as char);
        let right_ok = end == b.len() || !is_ident_char(b[end] as char);
        if left_ok && right_ok {
            count += 1;
            pos = end;
        } else {
            pos = start + 1;
        }
    }
    count
}

fn parse_ptr_decl(line: &str) -> Option<(&str, &str)> {
    let t = line.trim().strip_suffix(';')?;
    let star = t.find('*')?;
    let ty = t[..star].trim();
    let var = t[star + 1..].trim();
    if elem_size_of(ty).is_some() && is_ident(var) {
        Some((ty, var))
    } else {
        None
    }
}

fn parse_assign(line: &str) -> Option<(&str, &str)> {
    let t = line.trim().strip_suffix(';')?;
    let eq = t.find('=')?;
    if t.as_bytes().get(eq + 1) == Some(&b'=') {
        return None;
    }
    let lhs = t[..eq].trim();
    if !is_ident(lhs) {
        return None;
    }
    let rhs = t[eq + 1..].trim();
    Some((lhs, rhs))
}

fn parse_step_add(line: &str) -> Option<(&str, u64)> {
    let t = line.trim().strip_suffix(';')?;
    if let Some(v) = t.strip_suffix("++") {
        let v = v.trim();
        if is_ident(v) {
            return Some((v, 1));
        }
    }
    if let Some(v) = t.strip_prefix("++") {
        let v = v.trim();
        if is_ident(v) {
            return Some((v, 1));
        }
    }
    let pe = t.find("+=")?;
    let lhs = t[..pe].trim();
    let rhs: u64 = t[pe + 2..].trim().parse().ok()?;
    if is_ident(lhs) && rhs > 0 {
        Some((lhs, rhs))
    } else {
        None
    }
}

fn parse_while_cmp(cond: &str) -> Option<(&str, &str, &str)> {
    let t = cond.trim();
    for op in ["!=", "<"] {
        if let Some(pos) = t.find(op) {
            let lhs = strip_cast(&t[..pos]).trim();
            let rhs = strip_cast(&t[pos + op.len()..]).trim();
            if is_ident(lhs) && !rhs.is_empty() {
                return Some((lhs, op, rhs));
            }
        }
    }
    None
}

fn try_rewrite_function(source: &str, fn_start: usize, fn_end: usize) -> Vec<String> {
    let func = &source[fn_start..fn_end];
    let Some(open_brace) = func.find('{') else { return vec![] };
    let Some(close_brace) = close_delim(func, open_brace, b'{', b'}') else { return vec![] };
    let body = &func[open_brace + 1..close_brace - 1];
    let after_func = &func[close_brace..];

    // Find `do { ... } while (...);`
    let mut search_from = 0;
    let mut found_loop = None;
    while let Some(rel) = body[search_from..].find("do") {
        let at = search_from + rel;
        let left_ok = at == 0 || !is_ident_char(body.as_bytes()[at - 1] as char);
        let after_do = at + 2;
        let right_ok = after_do < body.len() && !is_ident_char(body.as_bytes()[after_do] as char);
        if left_ok && right_ok {
            let rest = &body[after_do..];
            let trimmed = rest.trim_start();
            if trimmed.starts_with('{') {
                let brace_pos = after_do + (rest.len() - trimmed.len());
                if let Some(brace_end) = close_delim(body, brace_pos, b'{', b'}') {
                    let after_brace = &body[brace_end..];
                    let t_while = after_brace.trim_start();
                    if let Some(after_kw) = t_while.strip_prefix("while") {
                        let t_paren = after_kw.trim_start();
                        if t_paren.starts_with('(') {
                            let paren_off = body.len() - t_paren.len();
                            if let Some(paren_end) = close_delim(body, paren_off, b'(', b')') {
                                let after_paren = &body[paren_end..];
                                let t_semi = after_paren.trim_start();
                                if t_semi.starts_with(';') {
                                    let loop_end = body.len() - t_semi.len() + 1;
                                    let cond = &body[paren_off + 1..paren_end - 1];
                                    found_loop = Some((at, brace_pos, brace_end, loop_end, cond));
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
        search_from = after_do;
    }
    let Some((do_start, brace_pos, brace_end, loop_end, while_cond)) = found_loop else {
        return vec![];
    };

    let Some((ptr_var, _op, end_rhs)) = parse_while_cmp(while_cond) else {
        return vec![];
    };

    let pre_loop = &body[..do_start];
    let loop_inner = &body[brace_pos + 1..brace_end - 1];
    let post_loop = &body[loop_end..];

    // Check pointer declaration and element size.
    let mut ptr_elem_size = None;
    for line in pre_loop.lines() {
        if let Some((ty, var)) = parse_ptr_decl(line) {
            if var == ptr_var {
                ptr_elem_size = elem_size_of(ty);
                break;
            }
        }
    }
    let Some(elem_size) = ptr_elem_size else { return vec![] };

    // Verify `ptr` is stepped by 1 inside the loop and not used after the loop.
    if contains_ident(post_loop, ptr_var) {
        return vec![];
    }
    let mut ptr_step_line_idx = None;
    for (idx, line) in loop_inner.lines().enumerate() {
        if let Some((v, step)) = parse_step_add(line) {
            if v == ptr_var && step == 1 {
                if ptr_step_line_idx.is_some() {
                    return vec![];
                }
                ptr_step_line_idx = Some(idx);
            }
        }
    }
    let Some(ptr_step_line_idx) = ptr_step_line_idx else { return vec![] };

    // Find `ptr = (T *)&D_BASE;` in pre_loop.
    let mut base_sym_addr = None;
    for line in pre_loop.lines() {
        if let Some((lhs, rhs)) = parse_assign(line) {
            if lhs == ptr_var {
                base_sym_addr = parse_sym_addr_expr(rhs);
            }
        }
    }
    let Some((base_sym, base_addr)) = base_sym_addr else { return vec![] };

    // Resolve loop end address (direct or via local `tgt = (T *)&D_END;`).
    let mut tgt_var: Option<&str> = None;
    let end_addr = if let Some((_, addr)) = parse_sym_addr_expr(end_rhs) {
        addr
    } else if is_ident(end_rhs) {
        let mut found = None;
        for line in pre_loop.lines() {
            if let Some((lhs, rhs)) = parse_assign(line) {
                if lhs == end_rhs {
                    found = parse_sym_addr_expr(rhs).map(|(_, a)| a);
                }
            }
        }
        tgt_var = Some(end_rhs);
        match found {
            Some(a) => a,
            None => return vec![],
        }
    } else {
        return vec![];
    };

    if end_addr <= base_addr || (end_addr - base_addr) % elem_size != 0 {
        return vec![];
    }
    let count = (end_addr - base_addr) / elem_size;
    if !(2..=1024).contains(&count) {
        return vec![];
    }

    // Collect constant bounds (`lim = &D_LIM`) and variable bounds (`end = &D_BASE + key`).
    let mut const_bounds: Vec<(&str, u64)> = vec![];
    let mut var_bounds: Vec<(&str, &str)> = vec![];
    for line in pre_loop.lines() {
        let Some((lhs, rhs)) = parse_assign(line) else { continue };
        if lhs == ptr_var || Some(lhs) == tgt_var {
            continue;
        }
        if contains_ident(post_loop, lhs) {
            continue;
        }
        if let Some((_, addr)) = parse_sym_addr_expr(rhs) {
            if addr > base_addr && addr < end_addr && (addr - base_addr) % elem_size == 0 {
                let lim_idx = (addr - base_addr) / elem_size;
                if !const_bounds.iter().any(|(v, _)| *v == lhs) {
                    const_bounds.push((lhs, lim_idx));
                }
            }
        } else if let Some(key) = parse_var_bound_expr(rhs, base_sym, elem_size) {
            if !var_bounds.iter().any(|(v, _)| *v == lhs) {
                var_bounds.push((lhs, key));
            }
        }
    }

    // Collect lockstep byte-offset locals (`off = 0;` before loop, `off += stride;` in loop).
    let mut lockstep_offsets: Vec<(&str, u64)> = vec![];
    for line in pre_loop.lines() {
        let Some((lhs, rhs)) = parse_assign(line) else { continue };
        if rhs != "0" || lhs == ptr_var || contains_ident(post_loop, lhs) {
            continue;
        }
        let mut stride = None;
        let mut bad = false;
        for lline in loop_inner.lines() {
            if let Some((v, s)) = parse_step_add(lline) {
                if v == lhs {
                    if stride.is_some() {
                        bad = true;
                    } else {
                        stride = Some(s);
                    }
                }
            } else if let Some((v, _)) = parse_assign(lline) {
                if v == lhs {
                    bad = true;
                }
            }
        }
        if !bad {
            if let Some(s) = stride {
                if (1..=64).contains(&s) && !lockstep_offsets.iter().any(|(v, _)| *v == lhs) {
                    lockstep_offsets.push((lhs, s));
                }
            }
        }
    }

    // Require at least one extra LFTR indicator (a variable bound, constant bound, or lockstep offset)
    // so we don't blindly rewrite trivial pointer walks.
    if var_bounds.is_empty() && const_bounds.is_empty() && lockstep_offsets.is_empty() {
        return vec![];
    }

    // Pick a fresh index variable name.
    let Some(idx_var) = ["i", "idx", "lftr_i", "_idx"]
        .into_iter()
        .find(|cand| !contains_ident(func, cand))
    else {
        return vec![];
    };

    // Build rewritten loop body (placing `i++;` at the end of the body, after any other
    // step statements like `y -= 9;`).
    let mut new_loop_lines: Vec<String> = vec![];
    let mut step_indent = "        ".to_string();
    for (lidx, line) in loop_inner.lines().enumerate() {
        if lidx == ptr_step_line_idx {
            step_indent = line[..line.len() - line.trim_start().len()].to_string();
            continue;
        }
        if let Some((v, _)) = parse_step_add(line) {
            if lockstep_offsets.iter().any(|(ov, _)| *ov == v) {
                continue;
            }
        }
        let mut l = line.to_string();
        l = l.replace(&format!("*{ptr_var}"), &format!("{base_sym}[{idx_var}]"));
        for &(bvar, key) in &var_bounds {
            l = replace_ptr_cmp(&l, ptr_var, bvar, idx_var, key);
        }
        for &(lvar, lim_idx) in &const_bounds {
            l = replace_ptr_cmp(&l, ptr_var, lvar, idx_var, &lim_idx.to_string());
        }
        for &(ovar, stride) in &lockstep_offsets {
            if stride == 1 {
                l = replace_ident(&l, ovar, idx_var);
            } else {
                l = replace_ident(&l, ovar, &format!("{idx_var} * {stride}"));
            }
        }
        new_loop_lines.push(l);
    }
    new_loop_lines.push(format!("{step_indent}{idx_var}++;"));
    let new_loop_inner = new_loop_lines.join("\n").trim_matches('\n').to_string();
    if contains_ident(&new_loop_inner, ptr_var) {
        return vec![];
    }

    // Determine which helper locals are completely eliminated.
    let mut removed_locals: Vec<&str> = vec![];
    if let Some(tv) = tgt_var {
        if !contains_ident(&new_loop_inner, tv) && !contains_ident(post_loop, tv) {
            removed_locals.push(tv);
        }
    }
    for &(lv, _) in &const_bounds {
        if !contains_ident(&new_loop_inner, lv) {
            removed_locals.push(lv);
        }
    }
    for &(bv, _) in &var_bounds {
        if !contains_ident(&new_loop_inner, bv) {
            removed_locals.push(bv);
        }
    }
    for &(ov, _) in &lockstep_offsets {
        if !contains_ident(&new_loop_inner, ov) {
            removed_locals.push(ov);
        }
    }

    // Collect key variables to widen (`u8`/`s8`/`u16`/`s16` -> `s32`).
    let mut widen_keys: Vec<&str> = vec![];
    for &(_, key) in &var_bounds {
        if !widen_keys.contains(&key) {
            widen_keys.push(key);
        }
    }

    // Rewrite pre_loop (declarations and initializations).
    let mut new_pre_lines: Vec<String> = vec![];
    for line in pre_loop.lines() {
        let indent = &line[..line.len() - line.trim_start().len()];
        let trimmed = line.trim();
        if let Some((_, var)) = parse_ptr_decl(line) {
            if var == ptr_var {
                new_pre_lines.push(format!("{indent}s32 {idx_var};"));
                continue;
            }
            if removed_locals.contains(&var) {
                continue;
            }
        }
        // Check scalar declarations for removed lockstep offsets or narrowed compare keys.
        if let Some(decl_body) = trimmed.strip_suffix(';') {
            let parts: Vec<&str> = decl_body.split_whitespace().collect();
            if parts.len() == 2 && is_ident(parts[1]) {
                let (ty, var) = (parts[0], parts[1]);
                if removed_locals.contains(&var) {
                    continue;
                }
                if widen_keys.contains(&var) && matches!(ty, "u8" | "s8" | "u16" | "s16") {
                    new_pre_lines.push(format!("{indent}s32 {var};"));
                    continue;
                }
            }
        }
        if let Some((lhs, _)) = parse_assign(line) {
            if lhs == ptr_var {
                new_pre_lines.push(format!("{indent}{idx_var} = 0;"));
                continue;
            }
            if removed_locals.contains(&lhs) {
                continue;
            }
        }
        new_pre_lines.push(line.to_string());
    }
    let mut new_pre = new_pre_lines.join("\n");
    if pre_loop.ends_with('\n') && !new_pre.ends_with('\n') {
        new_pre.push('\n');
    }

    // Helper to assemble full file with `extern T D_BASE;` -> `extern T D_BASE[];`.
    let build_file = |pre: &str, inner: &str| -> String {
        let new_body = format!(
            "{pre}do {{\n{inner}\n    }} while ({idx_var} < {count});{post_loop}"
        );
        let new_func = format!("{}{new_body}}}{after_func}", &func[..open_brace + 1]);
        let mut full = format!("{}{new_func}{}", &source[..fn_start], &source[fn_end..]);
        let scalar_ext = format!(" {base_sym};");
        let array_ext = format!(" {base_sym}[];");
        if full.contains(&scalar_ext) {
            full = full.replace(&scalar_ext, &array_ext);
        }
        full
    };

    let mut results = vec![];
    results.push(build_file(&new_pre, &new_loop_inner));

    // Variant 2: when a single compare key is compared 2+ times in the loop, also emit a
    // loop-invariant copy (`s32 key_copy = key;`) so dual-LFTR register allocation order can flip.
    if let Some(&key) = widen_keys.first() {
        if count_ident_occurrences(&new_loop_inner, key) >= 2 {
            if let Some(copy_name) = ["key", "key_copy", "lftr_key"]
                .into_iter()
                .find(|cand| !contains_ident(func, cand) && *cand != idx_var)
            {
                let mut pre2_lines: Vec<String> = new_pre.lines().map(|l| l.to_string()).collect();
                let decl_pos = pre2_lines
                    .iter()
                    .position(|l| l.trim() == format!("s32 {idx_var};"));
                if let Some(dp) = decl_pos {
                    let indent = &pre2_lines[dp][..pre2_lines[dp].len() - pre2_lines[dp].trim_start().len()];
                    let decl_line = format!("{indent}s32 {copy_name};");
                    pre2_lines.insert(dp + 1, decl_line);
                }
                let last_indent = pre2_lines
                    .last()
                    .map(|l| &l[..l.len() - l.trim_start().len()])
                    .unwrap_or("    ")
                    .to_string();
                pre2_lines.push(format!("{last_indent}{copy_name} = {key};"));
                let mut pre2 = pre2_lines.join("\n");
                pre2.push('\n');
                let inner2 = replace_ident(&new_loop_inner, key, copy_name);
                results.push(build_file(&pre2, &inner2));
            }
        }
    }

    results.truncate(LIMIT);
    results
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fn_start, fn_end)) = find(source, name) else {
        return vec![];
    };
    let text: String = source.iter().collect();
    // Convert char offsets from `find` to byte offsets in `text`.
    let byte_start = text.char_indices().nth(fn_start).map(|(i, _)| i).unwrap_or(text.len());
    let byte_end = text.char_indices().nth(fn_end).map(|(i, _)| i).unwrap_or(text.len());
    if byte_start >= byte_end || byte_end > text.len() {
        return vec![];
    }
    let mut out = vec![];
    for child in try_rewrite_function(&text, byte_start, byte_end) {
        let item = (cs(FAMILY), cs(&child));
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "lftr_pointer_loop_to_index.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, fn_name: &str) -> Vec<String> {
        variants(&cs(src), &cs(fn_name))
            .into_iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn rewrites_lftr_pointer_loop_with_bounds_and_lockstep_offset() {
        let src = "\
extern s32 D_80327130;
extern s32 D_80327168;
extern s32 D_80327170;

void func_802CA4E8(u8 *arg0) {
    s32 *var_s0;
    s32 *end;
    s32 *end2;
    s32 var_s1;
    s32 var_s2;
    u8 var_s3;
    s32 *tgt;
    s32 *lim;
    u32 c;

    var_s3 = arg0[0x1B];
    var_s2 = 0;
    var_s0 = (s32 *)&D_80327130;
    var_s1 = 0xA3;
    end = (s32 *)&D_80327130 + var_s3;
    end2 = (s32 *)((s32)&D_80327130 + (var_s3 << 2));
    lim = (s32 *)&D_80327168;
    tgt = (s32 *)&D_80327170;
    do {
        c = (var_s0 == end) ? 0xFF : 0x80;
        drawTextAt(0x1F, var_s1, *var_s0);
        c = (var_s0 == end2) ? 0xFF : 0x80;
        if ((u32)var_s0 < (u32)lim) {
            func_802CA660(arg0, 0x8D, var_s1, *(s32 *)(arg0 + var_s2 + 0x38));
        }
        var_s0 += 1;
        var_s1 -= 9;
        var_s2 += 4;
    } while (var_s0 != tgt);
}
";
        let out = run(src, "func_802CA4E8");
        assert_eq!(out.len(), 2, "expected index + key-copy variants");
        let v0 = &out[0];
        assert!(v0.contains("extern s32 D_80327130[];"), "{v0}");
        assert!(v0.contains("s32 i;"), "{v0}");
        assert!(v0.contains("s32 var_s3;"), "{v0}");
        assert!(v0.contains("i = 0;"), "{v0}");
        assert!(v0.contains("c = (i == var_s3) ? 0xFF : 0x80;"), "{v0}");
        assert!(v0.contains("drawTextAt(0x1F, var_s1, D_80327130[i]);"), "{v0}");
        assert!(v0.contains("if (i < 14)"), "{v0}");
        assert!(v0.contains("*(s32 *)(arg0 + i * 4 + 0x38)"), "{v0}");
        assert!(v0.contains("} while (i < 16);"), "{v0}");
        assert!(!v0.contains("var_s0"), "{v0}");
        assert!(!v0.contains("var_s2"), "{v0}");

        let v1 = &out[1];
        assert!(v1.contains("s32 key;"), "{v1}");
        assert!(v1.contains("key = var_s3;"), "{v1}");
        assert!(v1.contains("c = (i == key) ? 0xFF : 0x80;"), "{v1}");
    }

    #[test]
    fn skips_trivial_pointer_walk_without_lftr_bounds_or_lockstep() {
        let src = "\
extern s32 D_80327130;
extern s32 D_80327170;

void f(void) {
    s32 *p;
    p = (s32 *)&D_80327130;
    do {
        g(*p);
        p += 1;
    } while (p != (s32 *)&D_80327170);
}
";
        assert!(run(src, "f").is_empty());
    }
}
