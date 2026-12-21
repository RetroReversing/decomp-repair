//! callee_bitcast_float_arg: a callee prototype declares a 32-bit integer parameter (`s32`/`u32`/`int`)
//! where every call in the function passes a pointer-bitcast of a float local or float array element
//! (`*(s32 *)&x` or `*(s32 *)&sp28[0]`). Retypes the prototype parameter to `f32`/`float`, drops the
//! bitcast at every call site, and (as a combined child) inlines an immediately preceding dead store
//! (`sp28[0] = expr;`) directly into the call argument.
//!
//! On MIPS O32 (e.g. IDO 7.1 `-O2`), a float parameter after a leading pointer/integer parameter is
//! passed in an integer register (`$a1`/`$a2`/`$a3`) via `mfc1 $a1, $f10` (or `lw $a1, off($sp)` if
//! spilled). Because `$a1` is an integer register, m2c and earlier attempts often declare the callee
//! with `s32` and pass `*(s32 *)&sp28[0]`, forcing IDO to emit a stack round-trip (`swc1` + `lw`)
//! instead of `mfc1`. Retyping the callee parameter to `f32`, dropping the bitcast, and inlining the
//! preceding single-use store closes `402 -> 12` on an N64 vehicle update function (`func_802B3AC0`,
//! `aero-fighters-assaul`), after which existing `commute_factor` and `scalar_slot_swap` reach `0`.
use std::collections::HashMap;

use super::{cs, RustRepairMeta};

const FAMILY: &str = "callee_bitcast_float_arg";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const INT_TYPES: &[&str] = &[
    "s32",
    "u32",
    "int",
    "unsigned int",
    "signed int",
    "long",
    "unsigned long",
    "M2C_UNK",
    "M2C_UNK32",
];

fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn close_of(s: &str, open: usize) -> Option<usize> {
    let (o, c) = match s[open..].chars().next()? {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        '[' => ('[', ']'),
        _ => return None,
    };
    let mut depth = 0i32;
    for (i, ch) in s[open..].char_indices() {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(open + i);
            }
        }
    }
    None
}

fn words(s: &str, word: &str) -> Vec<usize> {
    let b = s.as_bytes();
    s.match_indices(word)
        .map(|(i, _)| i)
        .filter(|&i| {
            (i == 0 || !ident(b[i - 1] as char))
                && b.get(i + word.len()).is_none_or(|c| !ident(*c as char))
        })
        .collect()
}

/// Split a comma-separated list inside `s[start..end]` respecting nested `()`, `[]`, `{}`.
/// Returns `(arg_start, arg_end)` byte offsets relative to `s`.
fn split_top_level_commas(s: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut cur = start;
    for (i, ch) in s[start..end].char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push((cur, start + i));
                cur = start + i + 1;
            }
            _ => {}
        }
    }
    if cur <= end {
        parts.push((cur, end));
    }
    parts
}

/// Collect `f32`/`float` local scalar and array variable names declared inside `body`.
/// Maps variable name -> `"f32"` or `"float"`.
fn float_locals(body: &str) -> HashMap<String, &'static str> {
    let mut map = HashMap::new();
    for line in body.lines() {
        let trimmed = line.trim();
        let Some(stmt) = trimmed.strip_suffix(';') else { continue };
        let (fty, rest) = if let Some(r) = stmt.strip_prefix("f32") {
            if !r.starts_with(char::is_whitespace) {
                continue;
            }
            ("f32", r.trim())
        } else if let Some(r) = stmt.strip_prefix("float") {
            if !r.starts_with(char::is_whitespace) {
                continue;
            }
            ("float", r.trim())
        } else {
            continue;
        };
        if rest.contains('*') || rest.contains('(') || rest.contains('=') {
            continue;
        }
        for item in rest.split(',') {
            let item = item.trim();
            let base = item.split('[').next().unwrap_or("").trim();
            if !base.is_empty() && base.chars().all(ident) && !base.starts_with(|c: char| c.is_ascii_digit()) {
                map.insert(base.to_string(), fty);
            }
        }
    }
    map
}

/// Parse an integer-bitcast argument `*(s32 *)&expr` (with optional whitespace/parens).
/// Returns the inner lvalue expression (e.g. `"sp28[3]"` or `"tmp"`) and its base identifier.
fn parse_int_bitcast_arg(arg: &str) -> Option<(String, String)> {
    let mut t = arg.trim();
    // Strip optional outer parens
    while t.starts_with('(') && t.ends_with(')') && close_of(t, 0) == Some(t.len() - 1) {
        t = t[1..t.len() - 1].trim();
    }
    let after_star = t.strip_prefix('*')?.trim_start();
    if !after_star.starts_with('(') {
        return None;
    }
    let cast_close = close_of(after_star, 0)?;
    let cast_inner = after_star[1..cast_close].trim();
    let ptr_base = cast_inner.strip_suffix('*')?.trim();
    let norm_ty = ptr_base.split_whitespace().collect::<Vec<_>>().join(" ");
    if !INT_TYPES.contains(&norm_ty.as_str()) {
        return None;
    }
    let mut after_cast = after_star[cast_close + 1..].trim_start();
    while after_cast.starts_with('(')
        && after_cast.ends_with(')')
        && close_of(after_cast, 0) == Some(after_cast.len() - 1)
    {
        after_cast = after_cast[1..after_cast.len() - 1].trim();
    }
    let mut lval = after_cast.strip_prefix('&')?.trim();
    while lval.starts_with('(') && lval.ends_with(')') && close_of(lval, 0) == Some(lval.len() - 1) {
        lval = lval[1..lval.len() - 1].trim();
    }
    if lval.is_empty() {
        return None;
    }
    // Accept plain identifier `foo` or array subscript `foo[idx]`
    let base = lval.split('[').next()?.trim();
    if base.is_empty() || !base.chars().all(ident) || base.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    if lval.len() > base.len() {
        let idx_part = &lval[base.len()..];
        if !idx_part.starts_with('[') || close_of(idx_part, 0) != Some(idx_part.len() - 1) {
            return None;
        }
    }
    Some((lval.to_string(), base.to_string()))
}

struct ProtoParam {
    start: usize,
    end: usize,
    pname: Option<String>,
}

struct ProtoDecl {
    callee: String,
    params: Vec<Option<ProtoParam>>,
}

/// Parse a prototype parameter string to see if it is a 32-bit integer type (with optional name).
fn parse_int_proto_param(param: &str) -> Option<Option<String>> {
    let trimmed = param.trim();
    if trimmed.is_empty() || trimmed.contains('*') || trimmed.contains('[') || trimmed.contains('(') {
        return None;
    }
    let toks: Vec<&str> = trimmed.split_whitespace().collect();
    if toks.is_empty() {
        return None;
    }
    let full = toks.join(" ");
    if INT_TYPES.contains(&full.as_str()) {
        return Some(None);
    }
    if toks.len() >= 2 {
        let ty = toks[..toks.len() - 1].join(" ");
        let pname = toks[toks.len() - 1];
        if INT_TYPES.contains(&ty.as_str())
            && pname.chars().all(ident)
            && !pname.starts_with(|c: char| c.is_ascii_digit())
        {
            return Some(Some(pname.to_string()));
        }
    }
    None
}

/// Find file-scope prototype declarations `ret callee(p0, p1, ...);` before `func_start`.
fn find_prototypes(src: &str, func_start: usize, self_name: &str) -> Vec<ProtoDecl> {
    let mut out = Vec::new();
    let prefix = &src[..func_start];
    let mut line_off = 0usize;
    for raw_line in prefix.split_inclusive('\n') {
        let line = raw_line.trim();
        if !line.starts_with('#') && !line.starts_with("//") && line.ends_with(");") {
            if let Some(open_rel) = raw_line.find('(') {
                let open_abs = line_off + open_rel;
                if let Some(close_abs) = close_of(src, open_abs) {
                    let after_close = src[close_abs + 1..line_off + raw_line.len()].trim();
                    if after_close == ";" {
                        let before_paren = src[line_off..open_abs].trim_end();
                        let name_start = before_paren
                            .rfind(|c: char| !ident(c))
                            .map_or(0, |i| i + 1);
                        let callee = &before_paren[name_start..];
                        let ret_part = before_paren[..name_start].trim();
                        if !callee.is_empty()
                            && callee != self_name
                            && !ret_part.is_empty()
                            && !ret_part.starts_with("typedef")
                            && !callee.starts_with(|c: char| c.is_ascii_digit())
                        {
                            let raw_params = split_top_level_commas(src, open_abs + 1, close_abs);
                            let params = raw_params
                                .into_iter()
                                .map(|(ps, pe)| {
                                    let ptext = &src[ps..pe];
                                    let lead = ptext.len() - ptext.trim_start().len();
                                    let trail = ptext.len() - ptext.trim_end().len();
                                    let p_start = ps + lead;
                                    let p_end = pe - trail;
                                    parse_int_proto_param(&src[p_start..p_end]).map(|pname| {
                                        ProtoParam {
                                            start: p_start,
                                            end: p_end,
                                            pname,
                                        }
                                    })
                                })
                                .collect();
                            out.push(ProtoDecl {
                                callee: callee.to_string(),
                                params,
                            });
                        }
                    }
                }
            }
        }
        line_off += raw_line.len();
    }
    out
}

/// Try to inline an immediately preceding single-use store `lval = rhs;` into the call statement
/// in `src` (already rewritten to drop the bitcast), when `lval` is never referenced again after
/// the call statement in the remainder of the function body.
fn try_inline_preceding_stores(
    src: &str,
    callee: &str,
    param_idx: usize,
    body_open: usize,
    body_end: usize,
) -> Option<String> {
    // Work line-by-line within the function body for clean, exact statement matching.
    let body = &src[body_open..=body_end];
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    if lines.len() < 2 {
        return None;
    }
    let mut new_lines: Vec<Option<String>> = lines.iter().map(|l| Some((*l).to_string())).collect();
    let mut changed = false;

    for i in 1..lines.len() {
        let Some(cur_line) = new_lines[i].clone() else { continue };
        let Some(prev_line) = new_lines[i - 1].clone() else { continue };

        // Check if cur_line is a standalone call statement `callee(...);`
        let cur_trim = cur_line.trim();
        let Some(call_body) = cur_trim.strip_prefix(callee) else { continue };
        let call_body = call_body.trim_start();
        if !call_body.starts_with('(') || !call_body.ends_with(");") {
            continue;
        }
        let Some(c_close) = close_of(call_body, 0) else { continue };
        if c_close + 2 != call_body.len() {
            continue;
        }
        let args = split_top_level_commas(call_body, 1, c_close);
        let Some(&(as_, ae)) = args.get(param_idx) else { continue };
        let lval = call_body[as_..ae].trim();
        if lval.is_empty() {
            continue;
        }

        // Check if prev_line is `<lval> = <rhs>;`
        let prev_trim = prev_line.trim();
        let Some(after_lval) = prev_trim.strip_prefix(lval) else { continue };
        let after_lval = after_lval.trim_start();
        if !after_lval.starts_with('=') || after_lval.starts_with("==") {
            continue;
        }
        let rhs_with_semi = after_lval[1..].trim_start();
        let Some(rhs) = rhs_with_semi.strip_suffix(';') else { continue };
        let rhs = rhs.trim();
        if rhs.is_empty() || rhs.contains(';') {
            continue;
        }

        // Verify `lval` is not referenced anywhere after line `i` in the function body.
        let rest_of_body: String = new_lines[i + 1..]
            .iter()
            .filter_map(|opt| opt.as_deref())
            .collect();
        if rest_of_body.contains(lval) {
            continue;
        }

        // Replace argument `param_idx` in `cur_line` with `rhs` and delete `prev_line`.
        let callee_off = cur_line.find(callee)?;
        let paren_off = callee_off + callee.len() + (cur_line[callee_off + callee.len()..].find('(')?);
        let abs_as = paren_off + as_;
        let abs_ae = paren_off + ae;
        let orig_arg = &cur_line[abs_as..abs_ae];
        let lead_ws = &orig_arg[..orig_arg.len() - orig_arg.trim_start().len()];
        let trail_ws = &orig_arg[orig_arg.trim_end().len()..];
        let mut updated_cur = cur_line.clone();
        updated_cur.replace_range(abs_as..abs_ae, &format!("{lead_ws}{rhs}{trail_ws}"));
        new_lines[i - 1] = None;
        new_lines[i] = Some(updated_cur);
        changed = true;
    }

    if !changed {
        return None;
    }
    let new_body: String = new_lines.into_iter().flatten().collect();
    let mut out = String::with_capacity(src.len());
    out.push_str(&src[..body_open]);
    out.push_str(&new_body);
    out.push_str(&src[body_end + 1..]);
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let Some((func_at, open)) = words(&src, &fname).into_iter().find_map(|at| {
        let after = src[at + fname.len()..].trim_start();
        let paren = src.len() - after.len();
        if !after.starts_with('(') {
            return None;
        }
        let close = close_of(&src, paren)?;
        let rest = src[close + 1..].trim_start();
        rest.starts_with('{').then(|| (at, src.len() - rest.len()))
    }) else {
        return vec![];
    };
    let Some(end) = close_of(&src, open) else { return vec![] };
    let body = &src[open..=end];
    let flt_locals = float_locals(body);
    if flt_locals.is_empty() {
        return vec![];
    }

    let protos = find_prototypes(&src, func_at, &fname);
    let mut out = Vec::new();

    for proto in protos {
        // Find all call sites of `proto.callee` inside `body`.
        let mut call_args_list: Vec<Vec<(usize, usize)>> = Vec::new();
        for at in words(body, &proto.callee) {
            let after = body[at + proto.callee.len()..].trim_start();
            let paren = body.len() - after.len();
            if !after.starts_with('(') {
                continue;
            }
            let Some(close) = close_of(body, paren) else { continue };
            let args = split_top_level_commas(body, paren + 1, close);
            call_args_list.push(args);
        }
        if call_args_list.is_empty() {
            continue;
        }

        for (k, param_opt) in proto.params.iter().enumerate() {
            let Some(pp) = param_opt else { continue };
            let mut replacements: Vec<(usize, usize, String)> = Vec::new();
            let mut float_ty: Option<&'static str> = None;
            let mut all_match = true;

            for args in &call_args_list {
                let Some(&(as_, ae)) = args.get(k) else {
                    all_match = false;
                    break;
                };
                let raw_arg = &body[as_..ae];
                let Some((lval, base)) = parse_int_bitcast_arg(raw_arg) else {
                    all_match = false;
                    break;
                };
                let Some(&fty) = flt_locals.get(&base) else {
                    all_match = false;
                    break;
                };
                float_ty.get_or_insert(fty);
                let lead = raw_arg.len() - raw_arg.trim_start().len();
                let trail = raw_arg.len() - raw_arg.trim_end().len();
                replacements.push((open + as_ + lead, open + ae - trail, lval));
            }
            if !all_match || replacements.is_empty() {
                continue;
            }
            let fty = float_ty.unwrap_or("f32");

            // Build rewritten source (prototype retyped + bitcasts dropped).
            let mut child = src.clone();
            // Apply call-site replacements in reverse offset order (all are after proto).
            replacements.sort_by_key(|r| r.0);
            for (rs, re, lval) in replacements.into_iter().rev() {
                child.replace_range(rs..re, &lval);
            }
            let new_param = match &pp.pname {
                Some(pn) => format!("{fty} {pn}"),
                None => fty.to_string(),
            };
            child.replace_range(pp.start..pp.end, &new_param);

            // Re-find body bounds in `child` and try inlining immediately preceding dead stores.
            if let Some(inlined) = words(&child, &fname).into_iter().find_map(|at| {
                let after = child[at + fname.len()..].trim_start();
                let paren = child.len() - after.len();
                if !after.starts_with('(') {
                    return None;
                }
                let close = close_of(&child, paren)?;
                let rest = child[close + 1..].trim_start();
                if !rest.starts_with('{') {
                    return None;
                }
                let b_open = child.len() - rest.len();
                let b_end = close_of(&child, b_open)?;
                try_inline_preceding_stores(&child, &proto.callee, k, b_open, b_end)
            }) {
                out.push((FAMILY.to_string(), cs(&inlined)));
                if out.len() >= LIMIT {
                    return out;
                }
            }

            out.push((FAMILY.to_string(), cs(&child)));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "callee_bitcast_float_arg.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, fname: &str) -> Vec<String> {
        variants(&cs(src), &cs(fname))
            .into_iter()
            .map(|(_, t)| t.into_iter().collect())
            .collect()
    }

    #[test]
    fn retypes_callee_s32_param_and_inlines_preceding_float_store() {
        let src = "\
void mtxRotateAxis(f32 *, s32, s32);

void func_802B3AC0(u8 *arg0) {
    f32 mtx[16];
    f32 sp28[4];
    f32 var_fa0;
    if (arg0[0] != 0) {
        sp28[3] = 1.0f;
        mtxRotateAxis(mtx, *(s32 *)&sp28[3], 122);
        mtxRotateAxis(mtx, *(s32 *)&sp28[3], 122);
    }
    sp28[0] = (var_fa0 * -50.0f) * 2.0f;
    mtxRotateAxis(mtx, *(s32 *)&sp28[0], 0x78);
}
";
        let res = run(src, "func_802B3AC0");
        assert_eq!(res.len(), 2, "{res:?}");
        // First child: prototype retyped, bitcasts dropped, and dead store sp28[0] inlined.
        assert!(res[0].contains("void mtxRotateAxis(f32 *, f32, s32);"), "{}", res[0]);
        assert!(res[0].contains("mtxRotateAxis(mtx, sp28[3], 122);"), "{}", res[0]);
        assert!(!res[0].contains("sp28[0] ="), "{}", res[0]);
        assert!(
            res[0].contains("mtxRotateAxis(mtx, (var_fa0 * -50.0f) * 2.0f, 0x78);"),
            "{}",
            res[0]
        );
        // Second child: prototype retyped and bitcasts dropped without inlining.
        assert!(res[1].contains("void mtxRotateAxis(f32 *, f32, s32);"), "{}", res[1]);
        assert!(res[1].contains("mtxRotateAxis(mtx, sp28[0], 0x78);"), "{}", res[1]);
    }

    #[test]
    fn skips_non_float_lvalue_or_mixed_call_sites() {
        let int_src = "\
void g(f32 *, s32);
void f(void) {
    s32 x = 1;
    g(0, *(s32 *)&x);
}
";
        assert!(run(int_src, "f").is_empty());

        let mixed_src = "\
void g(f32 *, s32);
void f(void) {
    f32 x = 1.0f;
    g(0, *(s32 *)&x);
    g(0, 42);
}
";
        assert!(run(mixed_src, "f").is_empty());
    }
}
