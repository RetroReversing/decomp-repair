//! Rust-only repair: collapse m2c's parameter-copy local and comma-assigned allocation temporary
//! in an `||`-guarded allocation check directly onto the parameter.
//!
//! ```text
//! void *f(void *arg0) {                                void *f(void *arg0) {
//!     void *temp_v0;                                       if ((arg0 != NULL) ||
//!     u8 *var_s0;                                              ((arg0 = SystemHeap_Malloc(0xE24)) != NULL)) {
//!                                                  ->          init(arg0);
//!     var_s0 = arg0;                                           sub(((u8 *)arg0) + 0x1A4);
//!     if ((arg0 != NULL) || (temp_v0 = SystemHeap_Malloc(0xE24),
//!                            var_s0 = temp_v0, (temp_v0 != NULL))) {
//!         init(var_s0);                                    }
//!         sub(var_s0 + 0x1A4);                             return arg0;
//!     }                                                }
//!     return var_s0;
//! }
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, `func_8029206C` in Aero Fighters Assault):
//! Hypothesis (unconfirmed in IDO source, which is proprietary): C++ constructors with an optional
//! `this` allocation (`if (this != NULL || (this = alloc(size)) != NULL)`) are decompiled by m2c
//! using a separate `var_s0 = arg0` copy and a comma-expression temporary `temp_v0 = alloc(...)`.
//! Keeping `var_s0` separate causes IDO 7.1 to emit `sw $ra, 0x1c($sp)` before `bnez $a0`, whereas
//! assigning directly to `arg0` inside the `||` condition lets IDO schedule `move $s0, $a0` before
//! `bnez $a0` and place `sw $ra, 0x1c($sp)` in its delay slot, closing `func_8029206C` from 120 to 0.

use super::integer_repair_support::{edit, view_with_defines, IDENT};
use super::pattern_repairs::{close, re, re_m, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "or_alloc_param_collapse";
const LIMIT: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

type Text = Vec<char>;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn slice_str(t: &[char], a: usize, b: usize) -> String {
    t[a..b].iter().collect()
}

/// Top-level comma-separated spans inside `t[a..b]`.
fn comma_items(t: &[char], a: usize, b: usize) -> Vec<(usize, usize)> {
    let (mut out, mut depth, mut start) = (vec![], 0i32, a);
    for k in a..b {
        match t[k] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push((start, k));
                start = k + 1;
            }
            _ => {}
        }
    }
    out.push((start, b));
    out
}

/// Strip matching outer parentheses from `t[a..b]` (trimming whitespace).
fn strip_parens(t: &[char], mut a: usize, mut b: usize) -> (usize, usize) {
    loop {
        while a < b && t[a].is_whitespace() {
            a += 1;
        }
        while b > a && t[b - 1].is_whitespace() {
            b -= 1;
        }
        if a < b && t[a] == '(' {
            if let Some(past) = close(t, a, '(', ')') {
                if past == b {
                    a += 1;
                    b -= 1;
                    continue;
                }
            }
        }
        return (a, b);
    }
}

/// Find top-level `||` position inside `t[a..b]`.
fn find_top_or(t: &[char], a: usize, b: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut k = a;
    while k + 1 < b {
        match t[k] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '|' if depth == 0 && t[k + 1] == '|' => return Some(k),
            _ => {}
        }
        k += 1;
    }
    None
}

/// Parse parameter list of the function header right before `opening` (`{`) to find `param`
/// and whether its type is `void *`.
fn find_param_is_void_ptr(clean: &[char], opening: usize, param: &str) -> Option<bool> {
    let mut close_p = opening;
    while close_p > 0 && clean[close_p - 1].is_whitespace() {
        close_p -= 1;
    }
    if close_p == 0 || clean[close_p - 1] != ')' {
        return None;
    }
    close_p -= 1;
    let mut depth = 1i32;
    let mut open_p = close_p;
    while open_p > 0 {
        open_p -= 1;
        match clean[open_p] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    let params = comma_items(clean, open_p + 1, close_p);
    let pat = re(&format!(r"^(.*?)({IDENT})\s*$"));
    for (pa, pb) in params {
        let Some(m) = pat.match_at(&clean[pa..pb], 0) else {
            continue;
        };
        let name = slice_str(clean, pa + m[4].unwrap(), pa + m[5].unwrap());
        if name == param {
            let ty = slice_str(clean, pa + m[2].unwrap(), pa + m[3].unwrap());
            let norm: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
            let is_void_ptr =
                norm == "void *" || norm == "void*" || norm == "const void *" || norm == "const void*";
            return Some(is_void_ptr);
        }
    }
    None
}

/// Find a simple single-variable declaration line for `var` inside `clean[lo..hi]`.
/// Returns `(line_start, line_end, pointer_cast_type_if_non_void_ptr)`.
fn find_local_decl(clean: &[char], lo: usize, hi: usize, var: &str) -> Option<(usize, usize, Option<String>)> {
    let decl_re = re_m(&format!(
        r"^[ \t]*((?:const\s+|unsigned\s+|signed\s+|struct\s+|union\s+|enum\s+)?{IDENT}(?:\s*\*+))\s*{var}\s*;[ \t]*\n?"
    ));
    let m = decl_re.search(&clean[..hi], lo)?;
    let (s, e) = (m[0].unwrap(), m[1].unwrap());
    let raw_ty = slice_str(clean, m[2].unwrap(), m[3].unwrap());
    let ty = raw_ty.trim().to_string();
    let norm: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    let cast_ty = if norm == "void *" || norm == "void*" || norm == "const void *" || norm == "const void*" {
        None
    } else if norm.ends_with('*') {
        Some(ty)
    } else {
        None
    };
    Some((s, e, cast_ty))
}

fn count_ident_occurrences(clean: &[char], lo: usize, hi: usize, ident: &str) -> usize {
    let r = re(&format!(r"(?<![\w.>]){ident}\b"));
    let mut count = 0;
    let mut at = lo;
    while let Some(m) = r.search(&clean[..hi], at) {
        count += 1;
        at = m[1].unwrap();
    }
    count
}

fn has_address_taken(clean: &[char], lo: usize, hi: usize, ident: &str) -> bool {
    let r = re(&format!(r"(?&)\s*{ident}\b"));
    r.search(&clean[..hi], lo).is_some()
}

fn count_writes(clean: &[char], lo: usize, hi: usize, ident: &str) -> usize {
    let r = re(&format!(
        r"(?<![\w.>])(?:{ident}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|{ident}\s*(?:\+\+|--)|(?:\+\+|--)\s*{ident}\b)"
    ));
    let mut count = 0;
    let mut at = lo;
    while let Some(m) = r.search(&clean[..hi], at) {
        count += 1;
        at = m[1].unwrap();
    }
    count
}

fn next_non_ws(clean: &[char], mut i: usize, hi: usize) -> Option<char> {
    while i < hi && clean[i].is_whitespace() {
        i += 1;
    }
    if i < hi { Some(clean[i]) } else { None }
}

fn prev_non_ws(clean: &[char], mut i: usize, lo: usize) -> Option<char> {
    while i > lo && clean[i - 1].is_whitespace() {
        i -= 1;
    }
    if i > lo { Some(clean[i - 1]) } else { None }
}

/// Whether `var` at `clean[s..e]` needs a pointer cast when replaced by a `void *` parameter.
fn needs_ptr_cast(clean: &[char], lo: usize, hi: usize, s: usize, e: usize) -> bool {
    if let Some(nc) = next_non_ws(clean, e, hi) {
        if matches!(nc, '+' | '-' | '[') {
            return true;
        }
    }
    if let Some(pc) = prev_non_ws(clean, s, lo) {
        if pc == '*' {
            // Check whether `*` is unary dereference rather than multiplication.
            let mut k = s;
            while k > lo && clean[k - 1].is_whitespace() {
                k -= 1;
            }
            if k > lo && clean[k - 1] == '*' {
                let before_star = prev_non_ws(clean, k - 1, lo);
                if !matches!(before_star, Some(c) if is_ident_char(c) || c == ')' || c == ']') {
                    return true;
                }
            }
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, _defines)) = view_with_defines(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(closing) = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}') else {
        return vec![];
    };
    let (lo, hi) = (part.opening + 1, closing);

    // Match `var = arg;` (optionally with a simple cast) immediately followed by `if (`.
    let copy_if_re = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*(?:\([^)]*\)\s*)?({IDENT})\s*;[ \t]*\n[ \t]*if\s*\("
    ));
    let lhs_cmp_re = re(&format!(r"^({IDENT})\s*!=\s*(NULL|0)\s*$"));
    let tmp_assign_re = re(&format!(r"^\s*({IDENT})\s*=(?!=)\s*(.+?)\s*$"));
    let var_copy_re = re(&format!(r"^\s*({IDENT})\s*=(?!=)\s*({IDENT})\s*$"));
    let rhs_cmp_re = re(&format!(r"^({IDENT})\s*!=\s*(NULL|0)\s*$"));

    let mut out: Vec<Text> = vec![];
    let mut search_at = lo;
    while let Some(m) = copy_if_re.search(&clean[..hi], search_at) {
        let match_start = m[0].unwrap();
        let match_end = m[1].unwrap();
        search_at = match_end;

        let var = slice_str(clean, m[2].unwrap(), m[3].unwrap());
        let arg = slice_str(clean, m[4].unwrap(), m[5].unwrap());
        if var == arg {
            continue;
        }
        let Some(arg_is_void_ptr) = find_param_is_void_ptr(clean, part.opening, &arg) else {
            continue;
        };

        // Find the `if (` opening paren at match_end - 1.
        let if_open = match_end - 1;
        let Some(if_close) = close(clean, if_open, '(', ')') else {
            continue;
        };
        // Find the `if` line start (after the `\n` following `var = arg;`).
        let Some(nl_pos) = clean[match_start..match_end].iter().position(|&c| c == '\n') else {
            continue;
        };
        let copy_stmt_start = match_start;
        let copy_stmt_end = match_start + nl_pos + 1;

        let (cond_a, cond_b) = strip_parens(clean, if_open + 1, if_close - 1);
        let Some(or_pos) = find_top_or(clean, cond_a, cond_b) else {
            continue;
        };

        // LHS of `||`: `(arg != NULL)` or `(var != NULL)`.
        let (lhs_a, lhs_b) = strip_parens(clean, cond_a, or_pos);
        let Some(lm) = lhs_cmp_re.match_at(&clean[lhs_a..lhs_b], 0) else {
            continue;
        };
        let lhs_ident = slice_str(clean, lhs_a + lm[2].unwrap(), lhs_a + lm[3].unwrap());
        if lhs_ident != arg && lhs_ident != var {
            continue;
        }

        // RHS of `||`: `(tmp = EXPR, var = tmp, (tmp != NULL))` or `(var = EXPR, (var != NULL))`.
        let (rhs_a, rhs_b) = strip_parens(clean, or_pos + 2, cond_b);
        let parts = comma_items(clean, rhs_a, rhs_b);

        let (tmp_opt, alloc_expr, rhs_zero): (Option<String>, String, String) = if parts.len() == 3 {
            let (p0a, p0b) = parts[0];
            let Some(m0) = tmp_assign_re.match_at(&clean[p0a..p0b], 0) else {
                continue;
            };
            let tmp = slice_str(clean, p0a + m0[2].unwrap(), p0a + m0[3].unwrap());
            let expr = slice_str(clean, p0a + m0[4].unwrap(), p0a + m0[5].unwrap());

            let (p1a, p1b) = parts[1];
            let Some(m1) = var_copy_re.match_at(&clean[p1a..p1b], 0) else {
                continue;
            };
            let dst = slice_str(clean, p1a + m1[2].unwrap(), p1a + m1[3].unwrap());
            let src = slice_str(clean, p1a + m1[4].unwrap(), p1a + m1[5].unwrap());
            if dst != var || src != tmp {
                continue;
            }

            let (p2a, p2b) = strip_parens(clean, parts[2].0, parts[2].1);
            let Some(m2) = rhs_cmp_re.match_at(&clean[p2a..p2b], 0) else {
                continue;
            };
            let tested = slice_str(clean, p2a + m2[2].unwrap(), p2a + m2[3].unwrap());
            let zero = slice_str(clean, p2a + m2[4].unwrap(), p2a + m2[5].unwrap());
            if tested != tmp && tested != var {
                continue;
            }
            (Some(tmp), expr, zero)
        } else if parts.len() == 2 {
            let (p0a, p0b) = parts[0];
            let Some(m0) = tmp_assign_re.match_at(&clean[p0a..p0b], 0) else {
                continue;
            };
            let dst = slice_str(clean, p0a + m0[2].unwrap(), p0a + m0[3].unwrap());
            let expr = slice_str(clean, p0a + m0[4].unwrap(), p0a + m0[5].unwrap());
            if dst != var {
                continue;
            }

            let (p1a, p1b) = strip_parens(clean, parts[1].0, parts[1].1);
            let Some(m1) = rhs_cmp_re.match_at(&clean[p1a..p1b], 0) else {
                continue;
            };
            let tested = slice_str(clean, p1a + m1[2].unwrap(), p1a + m1[3].unwrap());
            let zero = slice_str(clean, p1a + m1[4].unwrap(), p1a + m1[5].unwrap());
            if tested != var {
                continue;
            }
            (None, expr, zero)
        } else {
            continue;
        };

        // Safety checks on `arg`, `var`, and `tmp`.
        if has_address_taken(clean, lo, hi, &var) || count_writes(clean, lo, hi, &arg) > 0 {
            continue;
        }
        // `var` must only be written twice: `var = arg;` and inside the comma group.
        if count_writes(clean, lo, hi, &var) != 2 {
            continue;
        }

        let Some((var_decl_s, var_decl_e, var_cast_ty)) = find_local_decl(clean, lo, copy_stmt_start, &var) else {
            continue;
        };

        let mut edits: Vec<Edit> = vec![];
        edits.push((var_decl_s, var_decl_e, vec![]));

        if let Some(ref tmp) = tmp_opt {
            if has_address_taken(clean, lo, hi, tmp) {
                continue;
            }
            // `tmp` may only appear in its declaration (1) and inside the comma group (3).
            let decl_info = find_local_decl(clean, lo, copy_stmt_start, tmp);
            let total_occ = count_ident_occurrences(clean, lo, hi, tmp);
            let rhs_occ = count_ident_occurrences(clean, rhs_a, rhs_b, tmp);
            let expected_other = if decl_info.is_some() { 1 } else { 0 };
            if total_occ != rhs_occ + expected_other {
                continue;
            }
            if let Some((ts, te, _)) = decl_info {
                edits.push((ts, te, vec![]));
            }
        }

        // Remove `var = arg;\n`.
        edits.push((copy_stmt_start, copy_stmt_end, vec![]));

        // Rewrite LHS if it tested `var` instead of `arg`.
        if lhs_ident == var {
            edits.push((lhs_a + lm[2].unwrap(), lhs_a + lm[3].unwrap(), cs(&arg)));
        }

        // Rewrite RHS of `||` to `((arg = EXPR) != ZERO)`.
        let mut rhs_outer_a = or_pos + 2;
        while rhs_outer_a < cond_b && clean[rhs_outer_a].is_whitespace() {
            rhs_outer_a += 1;
        }
        let mut rhs_outer_b = cond_b;
        while rhs_outer_b > rhs_outer_a && clean[rhs_outer_b - 1].is_whitespace() {
            rhs_outer_b -= 1;
        }
        edits.push((
            rhs_outer_a,
            rhs_outer_b,
            cs(&format!("(({arg} = {alloc_expr}) != {rhs_zero})")),
        ));

        // Replace every remaining use of `var` after `if_close` with `arg` (casting if needed).
        let var_read_re = re(&format!(r"(?<![\w.>]){var}\b"));
        let mut at = if_close;
        while let Some(rm) = var_read_re.search(&clean[..hi], at) {
            let (rs, re_end) = (rm[0].unwrap(), rm[1].unwrap());
            let replacement = if arg_is_void_ptr {
                if let Some(ref cast_ty) = var_cast_ty {
                    if needs_ptr_cast(clean, if_close, hi, rs, re_end) {
                        format!("(({cast_ty}){arg})")
                    } else {
                        arg.clone()
                    }
                } else {
                    arg.clone()
                }
            } else {
                arg.clone()
            };
            edits.push((rs, re_end, cs(&replacement)));
            at = re_end;
        }

        edits.sort_by_key(|e| (e.0, e.1));
        if edits.windows(2).any(|w| w[1].0 < w[0].1) {
            continue;
        }
        let cand = edit(source, &edits);
        if cand.as_slice() != source && !out.contains(&cand) {
            out.push(cand);
            if out.len() >= LIMIT {
                break;
            }
        }
    }

    out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "or_alloc_param_collapse.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    fn kids(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name)).into_iter().map(|(_, t)| s(&t)).collect()
    }

    const SRC: &str = "\
void *func_8029206C(void *arg0) {
    void *temp_v0;
    u8 *var_s0;

    var_s0 = arg0;
    if ((arg0 != NULL) || (temp_v0 = SystemHeap_Malloc(0xE24), var_s0 = temp_v0, (temp_v0 != NULL))) {
        func_803172C4(var_s0);
        M2C_FIELD(var_s0, M2C_UNK **, 0x1A0) = &D_8033F140;
        func_802D3CB0(var_s0 + 0x1A4);
        M2C_FIELD(var_s0, s8 *, 0xAD0) = 0x2E;
    }
    return var_s0;
}
";

    #[test]
    fn collapses_m2c_or_alloc_copy_onto_void_ptr_param() {
        let k = kids(SRC, "func_8029206C");
        assert_eq!(k.len(), 1, "{k:#?}");
        let out = &k[0];
        assert!(!out.contains("temp_v0"), "{out}");
        assert!(!out.contains("var_s0"), "{out}");
        assert!(
            out.contains("if ((arg0 != NULL) || ((arg0 = SystemHeap_Malloc(0xE24)) != NULL))"),
            "{out}"
        );
        assert!(out.contains("func_803172C4(arg0);"), "{out}");
        assert!(out.contains("M2C_FIELD(arg0, M2C_UNK **, 0x1A0) = &D_8033F140;"), "{out}");
        assert!(out.contains("func_802D3CB0(((u8 *)arg0) + 0x1A4);"), "{out}");
        assert!(out.contains("return arg0;"), "{out}");
    }

    #[test]
    fn skips_when_temp_used_outside_condition() {
        let changed = SRC.replace("return var_s0;", "return temp_v0;");
        assert!(kids(&changed, "func_8029206C").is_empty());
    }

    #[test]
    fn skips_when_var_reassigned_in_body() {
        let changed = SRC.replace(
            "func_803172C4(var_s0);",
            "func_803172C4(var_s0);\n        var_s0 = NULL;",
        );
        assert!(kids(&changed, "func_8029206C").is_empty());
    }

    #[test]
    fn works_without_cast_when_param_is_typed_ptr() {
        let typed = SRC.replace("void *arg0", "u8 *arg0");
        let k = kids(&typed, "func_8029206C");
        assert_eq!(k.len(), 1, "{k:#?}");
        assert!(k[0].contains("func_802D3CB0(arg0 + 0x1A4);"), "{}", k[0]);
    }
}
