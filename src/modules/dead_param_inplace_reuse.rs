//! Rust-only repair: when a single-assignment local variable is initialized from an expression
//! reading a same-typed function parameter that is dead afterwards (`temp = param * 6.0f;`),
//! rewrite the assignment to update the parameter in-place (`param = param * 6.0f;`), replace all
//! subsequent uses of the local with the parameter, and remove the now-unused local declaration.
//!
//! Unlike `source_variable_reuse` and `consumed_value_reuse`, this handles function parameters
//! (not just locals) and permits assignments inside one-shot `do { ... } while (0);` fences whose
//! result is used after the fence.
//!
//! Under IDO 7.1 (`-O2`), keeping a scaled float parameter in its argument register (`$f12`)
//! instead of introducing a new temporary avoids occupying `$f0`, freeing `$f0` for float
//! constants (`1.0f`) and eliminating cascaded FP register shifts across the function.
//!
//! Case: `func_802096F4` (136 insns, Aero Fighters Assault, `ido-7.1 -O2 -mips2 -G 0`):
//! rewriting `temp_fa0 = arg0 * 6.0f;` in-place as `arg0 = arg0 * 6.0f;` and removing `temp_fa0`
//! resolved all 27 FP regalloc rows in one step (135 -> 0).
use super::c_scan::{close, enclosing_block, header_before};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::{grp, rstrip};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "dead_param_inplace_reuse",
    families: &["dead_param_inplace_reuse"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "dead_param_inplace_reuse";
const MAX_VARIANTS: usize = 8;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn to_string(chars: &[char]) -> String {
    chars.iter().collect()
}

fn normalize_type(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_alnum = false;
    let mut pending_space = false;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            pending_space = true;
            continue;
        }
        let is_alnum = ch.is_ascii_alphanumeric() || ch == '_';
        if pending_space && prev_alnum && is_alnum {
            out.push(' ');
        }
        out.push(ch);
        prev_alnum = is_alnum;
        pending_space = false;
    }
    out
}

/// Extract `(param_name, normalized_type)` pairs from the function signature before `opening`.
fn parse_params(clean: &[char], fn_start: usize, opening: usize) -> Vec<(String, String)> {
    let header = to_string(&clean[fn_start..opening]);
    let Some(close_p) = header.rfind(')') else {
        return vec![];
    };
    let mut depth = 0usize;
    let mut open_p = None;
    for (idx, ch) in header[..=close_p].char_indices().rev() {
        match ch {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    open_p = Some(idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(open_p) = open_p else {
        return vec![];
    };
    let inner = header[open_p + 1..close_p].trim();
    if inner.is_empty() || inner == "void" {
        return vec![];
    }
    let mut params = Vec::new();
    for part in inner.split(',') {
        let p = part.trim();
        if p.is_empty() || p == "..." || p.contains('[') || p.contains('(') {
            continue;
        }
        // Split trailing identifier name from type.
        let name_start = p
            .char_indices()
            .rev()
            .take_while(|&(_, c)| c.is_ascii_alphanumeric() || c == '_')
            .last()
            .map(|(i, _)| i);
        let Some(ns) = name_start else {
            continue;
        };
        let name = &p[ns..];
        let ty = normalize_type(p[..ns].trim());
        if !name.is_empty()
            && !ty.is_empty()
            && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        {
            params.push((name.to_string(), ty));
        }
    }
    params
}

struct LocalDecl {
    name: String,
    ty: String,
    line_start: usize,
    line_end: usize,
}

/// Find single-variable local declarations `TYPE name;` in the function body.
fn parse_local_decls(clean: &[char], source: &[char], body_start: usize, body_end: usize) -> Vec<LocalDecl> {
    let decl_rx = re(&format!(
        r"(?m)^[ \t]*((?:(?:unsigned|signed|const|register|static)\s+)*[A-Za-z_]\w*(?:\s*\*+)?)\s+({IDENT})\s*;[ \t]*\r?\n?"
    ));
    let mut out = Vec::new();
    for m in finditer(&decl_rx, clean, body_start, body_end) {
        let raw_ty = to_string(grp(clean, &m, 1).unwrap());
        if matches!(
            raw_ty.trim(),
            "return" | "goto" | "else" | "case" | "typedef" | "extern" | "struct" | "union" | "enum"
        ) {
            continue;
        }
        let name = to_string(grp(clean, &m, 2).unwrap());
        let ty = normalize_type(&raw_ty);
        let (line_start, line_end) = (m[0].unwrap(), m[1].unwrap());
        // Ensure we don't drop a declaration if it isn't on its own line in source.
        if line_end <= source.len() {
            out.push(LocalDecl {
                name,
                ty,
                line_start,
                line_end,
            });
        }
    }
    out
}

/// Standalone identifier occurrences of `name` (excluding `.name` and `->name`) in `clean[low..high]`.
fn ident_uses(clean: &[char], name: &str, low: usize, high: usize) -> Vec<(usize, usize)> {
    let high = high.min(clean.len());
    let low = low.min(high);
    if low >= high {
        return vec![];
    }
    let pat = re(&format!(r"(?<![\w.]){}\b", esc(&cs(name))));
    pat.find_all(&clean[low..high])
        .into_iter()
        .filter(|m| {
            let abs = low + m[0].unwrap();
            !rstrip(&clean[..abs]).ends_with(&['-', '>'])
        })
        .map(|m| (low + m[0].unwrap(), low + m[1].unwrap()))
        .collect()
}

fn is_address_taken(clean: &[char], name: &str, low: usize, high: usize) -> bool {
    let pat = re(&format!(r"(?<!&)&\s*\(*\s*{}\b", esc(&cs(name))));
    pat.search(slice(clean, low, high), 0).is_some()
}

/// Check if an enclosing block is a real loop (`for`, `while`, or `do { ... } while (cond)` with `cond != 0`).
fn inside_real_loop(clean: &[char], pos: usize, body_start: usize) -> bool {
    let loop_for_while = re(r"^(?:for|while)\b");
    let loop_do = re(r"^do\b");
    let mut cur = match enclosing_block(clean, pos as isize, body_start as isize) {
        Some(b) => b,
        None => return true,
    };
    while cur >= body_start as isize {
        let Some(hdr) = header_before(clean, cur) else {
            return true;
        };
        if loop_for_while.match_at(&hdr, 0).is_some() {
            return true;
        }
        if loop_do.match_at(&hdr, 0).is_some() {
            let Some(closing) = close(clean, cur, &['{'], &['}']) else {
                return true;
            };
            if closing < 0 {
                return true;
            }
            let after_brace = to_string(&clean[closing as usize + 1..]);
            let trimmed = after_brace.trim_start();
            let is_while_zero = trimmed
                .strip_prefix("while")
                .map(|rest| {
                    let r = rest.trim_start();
                    r.strip_prefix('(')
                        .and_then(|inside| inside.split_once(')'))
                        .is_some_and(|(cond, _)| cond.trim() == "0")
                })
                .unwrap_or(false);
            if !is_while_zero {
                return true;
            }
        }
        cur = match enclosing_block(clean, cur, body_start as isize) {
            Some(b) => b,
            None => break,
        };
    }
    false
}

/// Check if there is a `goto` in the function and a label before `pos` (conservative backward-jump check).
fn has_backward_goto_risk(clean: &[char], body_start: usize, pos: usize, body_end: usize) -> bool {
    let goto_rx = re(r"\bgoto\b");
    if goto_rx.search(slice(clean, body_start, body_end), 0).is_none() {
        return false;
    }
    let label_rx = re(&format!(r"(?m)^[ \t]*{IDENT}\s*:(?!:)"));
    for m in finditer(&label_rx, clean, body_start, pos) {
        let text = to_string(slice(clean, m[0].unwrap(), m[1].unwrap()));
        let trimmed = text.trim();
        if !trimmed.starts_with("default") {
            return true;
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_start = part.opening + 1;
    let body_end = part.end;

    let params = parse_params(clean, 0, part.opening);
    if params.is_empty() {
        return vec![];
    }
    let locals = parse_local_decls(clean, source, body_start, body_end);
    if locals.is_empty() {
        return vec![];
    }

    let assign_rx = re(&format!(
        r"(?m)^[ \t]*({IDENT})\s*=(?!=)\s*([^;{{}}\n]+);[ \t]*(?:\r?\n|$)"
    ));
    let ident_rx = re(IDENT);
    let write_ops = |var: &str| {
        re(&format!(
            r"(?<![\w.>]){}\s*(?:=(?!=)|[+\-*/%&|^]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{}\b",
            esc(&cs(var)),
            esc(&cs(var))
        ))
    };

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for m in finditer(&assign_rx, clean, body_start, body_end) {
        let local_name = to_string(grp(clean, &m, 1).unwrap());
        let rhs_chars = grp(clean, &m, 2).unwrap();
        let (lhs_start, lhs_end) = (m[2].unwrap(), m[3].unwrap());
        let stmt_start = m[0].unwrap();
        let stmt_end = m[1].unwrap();

        let Some(decl) = locals.iter().find(|d| d.name == local_name) else {
            continue;
        };
        if decl.line_end > stmt_start {
            continue;
        }
        // `local_name` must not be address-taken and must be written exactly once in the body.
        if is_address_taken(clean, &local_name, body_start, body_end) {
            continue;
        }
        let writes = write_ops(&local_name).find_all(slice(clean, body_start, body_end));
        if writes.len() != 1 {
            continue;
        }
        // `local_name` must not be used before this assignment (after its declaration) and must be used after.
        if !ident_uses(clean, &local_name, decl.line_end, stmt_start).is_empty() {
            continue;
        }
        let after_uses = ident_uses(clean, &local_name, stmt_end, body_end);
        if after_uses.is_empty() {
            continue;
        }
        if inside_real_loop(clean, stmt_start, body_start) {
            continue;
        }
        if has_backward_goto_risk(clean, body_start, stmt_start, body_end) {
            continue;
        }

        // Find same-typed parameters mentioned in `rhs` that are dead after `stmt_end`.
        let mut seen_params: Vec<String> = Vec::new();
        for im in ident_rx.find_all(rhs_chars) {
            let ident = to_string(&rhs_chars[im[0].unwrap()..im[1].unwrap()]);
            if ident == local_name || seen_params.contains(&ident) {
                continue;
            }
            let Some((_, param_ty)) = params.iter().find(|(pn, _)| *pn == ident) else {
                continue;
            };
            if *param_ty != decl.ty {
                continue;
            }
            seen_params.push(ident.clone());
            if is_address_taken(clean, &ident, body_start, body_end) {
                continue;
            }
            // Parameter must not be mentioned anywhere after this assignment.
            if !ident_uses(clean, &ident, stmt_end, body_end).is_empty() {
                continue;
            }
            // Parameter must not be shadowed by a local of the same name.
            if locals.iter().any(|d| d.name == ident) {
                continue;
            }

            let mut edits: Vec<Edit> = Vec::with_capacity(after_uses.len() + 2);
            edits.push((decl.line_start, decl.line_end, vec![]));
            edits.push((lhs_start, lhs_end, cs(&ident)));
            for &(u0, u1) in &after_uses {
                edits.push((u0, u1, cs(&ident)));
            }
            let cand = edit(source, &edits);
            if cand != source && !out.iter().any(|(_, prev)| *prev == cand) {
                out.push((cs(FAMILY), cand));
                if out.len() >= MAX_VARIANTS {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_param_inplace_reuse.variants" => {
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
    fn reuses_dead_float_param_across_do_while_zero_fence() {
        let src = r#"void func_802096F4(f32 arg0, f32 arg1, f32 arg2, f32 *arg3) {
    f32 temp_fa0;
    s32 idx;
    do {
        if (arg0 < 0.0f) {
            arg0 += 1.0f;
        }
        temp_fa0 = arg0 * 6.0f;
    } while (0);
    idx = (s32) temp_fa0;
    *arg3 = (temp_fa0 - (f32) idx) * arg2;
}
"#;
        let out = variants(&cs(src), &cs("func_802096F4"));
        assert_eq!(out.len(), 1);
        assert_eq!(to_string(&out[0].0), "dead_param_inplace_reuse");
        let got = to_string(&out[0].1);
        assert!(!got.contains("temp_fa0"));
        assert!(got.contains("arg0 = arg0 * 6.0f;"));
        assert!(got.contains("idx = (s32) arg0;"));
        assert!(got.contains("*arg3 = (arg0 - (f32) idx) * arg2;"));
    }

    #[test]
    fn skips_param_still_read_after_assignment() {
        let src = r#"void f(f32 arg0, f32 *out) {
    f32 temp;
    temp = arg0 * 6.0f;
    *out = temp + arg0;
}
"#;
        let out = variants(&cs(src), &cs("f"));
        assert!(out.is_empty());
    }

    #[test]
    fn skips_assignment_inside_real_loop() {
        let src = r#"void f(s32 arg0, s32 n, s32 *out) {
    s32 temp;
    s32 i;
    for (i = 0; i < n; i++) {
        temp = arg0 + i;
        out[i] = temp;
    }
}
"#;
        let out = variants(&cs(src), &cs("f"));
        assert!(out.is_empty());
    }

    #[test]
    fn skips_mismatched_type() {
        let src = r#"void f(s32 arg0, f32 *out) {
    f32 temp;
    temp = (f32) arg0 * 6.0f;
    *out = temp;
}
"#;
        let out = variants(&cs(src), &cs("f"));
        assert!(out.is_empty());
    }
}
