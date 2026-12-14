//! Stage a dead `f32` local's self-product subexpression (`(v * v) * v`, `v * v`) or an inline
//! `*(f32 *)...` load inside a call argument back into that existing `f32` local right before
//! the call.
//!
//! Under IDO 7.1 `-O2`, an existing `f32` local (e.g. `var_fv0` in `$f0`) is not reused by the
//! local register allocator for anonymous subexpressions inside call arguments: `((v * v) * v)`
//! in `call(4, 3, (f64)(0.9959f - ((v * v) * v)), 0)` allocates `$f6`/`$f8`/`$f10` instead of
//! overwriting `$f0` with `mul.s $f0, $f4, $f0`, and an inline `*(f32 *)... + 240.0f` call
//! argument allocates `$f8`/`$f18` instead of reusing `$f0`, also shifting downstream rotating
//! float temporary registers (`$f4` vs `$f10`). Staging the subexpression back into the dead
//! `f32` local (`v = (v * v) * v;` / `v = *(f32 *)...;`) keeps the stack frame unchanged (unlike
//! declaring a fresh local) and lets IDO reuse `$f0`.
//!
//! Measured on `aero-fighters-assaul` `func_803015A8` (`ido-7.1 -O2 -mips2 -G 0 -non_shared
//! -Xcpluscomm -Wab,-r4300_mul -woff 649,838,712`, 119 insns): from the float-literal form
//! (score 65), staging `(var_fv0 * var_fv0) * var_fv0` back into `var_fv0` drops 65 -> 30, and
//! combining it with staging the inline `0x32AC` `f32` load back into `var_fv0` before
//! `func_802AFFF8` reaches 0 (byte-identical).

use super::arm_block_support::{brace_pairs, statements, KEYWORDS};
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{edit, split_args, view, View, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, lstrip, re, rstrip, slice};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "f32_call_arg_local_reuse",
    families: &["f32_call_arg_local_reuse"],
    needs: &["source", "name"],
    order: 167,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "f32_call_arg_local_reuse";
const LIMIT: usize = 12;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn word_in(word: &str, text: &str) -> bool {
    let b = text.as_bytes();
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let at = from + i;
        let end = at + word.len();
        let before = at == 0 || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_');
        let after = end >= b.len() || !(b[end].is_ascii_alphanumeric() || b[end] == b'_');
        if before && after {
            return true;
        }
        from = end;
    }
    false
}

/// Collect plain non-address-taken `f32` / `float` scalar local variable names declared in the
/// function body (address-taken locals live on the stack and are not register reuse targets).
fn f32_locals(part: &View) -> Vec<String> {
    let body = slice(&part.clean, part.opening + 1, part.end.saturating_sub(1));
    let decl = re(&format!(r"\b(?:f32|float)\s+({IDENT})\s*;"));
    let mut out = vec![];
    for m in finditer(&decl, body, 0, body.len()) {
        let name = st(group(body, &m, 1));
        let addr_of = re(&format!(r"(?&)\s*\b{}\b", regex_escape(&name)));
        if addr_of.search(body, 0).is_some() {
            continue;
        }
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// Return true if `var` is dead after `stmt_end` in the function body: either never mentioned
/// again, or its first subsequent mention is a plain assignment `var = <rhs without var>;`.
fn is_dead_after(clean: &[char], stmt_end: usize, func_end: usize, var: &str) -> bool {
    let tail = st(slice(clean, stmt_end, func_end.saturating_sub(1)));
    let b = tail.as_bytes();
    let mut from = 0;
    while let Some(i) = tail[from..].find(var) {
        let at = from + i;
        let end = at + var.len();
        let before = at == 0 || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_');
        let after = end >= b.len() || !(b[end].is_ascii_alphanumeric() || b[end] == b'_');
        if before && after {
            let after_var = tail[end..].trim_start();
            if after_var.starts_with('=') && !after_var.starts_with("==") {
                let rhs = after_var[1..].split(';').next().unwrap_or("");
                return !word_in(var, rhs);
            }
            return false;
        }
        from = end;
    }
    true
}

/// Strip one balanced pair of outer parentheses if they wrap the entire slice.
fn unwrap_outer_parens(expr: &str) -> &str {
    let t = expr.trim();
    if !(t.starts_with('(') && t.ends_with(')')) {
        return t;
    }
    let chars: Vec<char> = t.chars().collect();
    if close_paren(&chars, 0) == Some(chars.len()) {
        t[1..t.len() - 1].trim()
    } else {
        t
    }
}

/// Find the end of a balanced parenthesised expression or primary dereference operand starting at `pos`.
fn operand_end(chars: &[char], mut pos: usize) -> Option<usize> {
    while pos < chars.len() && chars[pos].is_whitespace() {
        pos += 1;
    }
    if pos >= chars.len() {
        return None;
    }
    if chars[pos] == '(' {
        return close_paren(chars, pos);
    }
    if chars[pos].is_ascii_alphabetic() || chars[pos] == '_' {
        let mut i = pos + 1;
        while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
            i += 1;
        }
        return Some(i);
    }
    None
}

/// Find a `*(f32 *)...` (or `(*((f32 *)...))`) subexpression inside `arg` (positions relative to `arg`).
fn find_f32_deref_in_arg(arg: &[char]) -> Option<(usize, usize)> {
    let cast_re = re(r"\*\s*\(\s*\(?\s*(?:f32|float)\s*\*\s*\)?\s*");
    for m in finditer(&cast_re, arg, 0, arg.len()) {
        let star = m[0].unwrap();
        let after_star = star + 1;
        // Find the `(` after `*` that starts the cast or `((f32 *)...)`.
        let mut p = after_star;
        while p < arg.len() && arg[p].is_whitespace() {
            p += 1;
        }
        if p >= arg.len() || arg[p] != '(' {
            continue;
        }
        let end = {
            // Case 1: `*((f32 *) expr)` -> outer `(` encloses both `(f32 *)` and `expr`.
            let outer_end = close_paren(arg, p)?;
            let inner = strip(&arg[p + 1..outer_end - 1]);
            let inner_cast = re(r"^\(\s*(?:f32|float)\s*\*\s*\)");
            if inner_cast.match_at(inner, 0).is_some() {
                outer_end
            } else {
                // Case 2: `*(f32 *) expr` -> `outer_end` is just the end of `(f32 *)`.
                operand_end(arg, outer_end)?
            }
        };
        // Expand to include a single enclosing `(...)` around `*(...)` if present.
        let (mut lo, mut hi) = (star, end);
        let mut l = lo;
        while l > 0 && arg[l - 1].is_whitespace() {
            l -= 1;
        }
        let mut r = hi;
        while r < arg.len() && arg[r].is_whitespace() {
            r += 1;
        }
        if l > 0 && arg[l - 1] == '(' && r < arg.len() && arg[r] == ')' {
            lo = l - 1;
            hi = r + 1;
        }
        // Require the load to be a proper subexpression (e.g. `load + 240.0f`) or a full argument,
        // and reject loads that contain function calls.
        let sub = &arg[lo..hi];
        let call_inside = re(&format!(r"{IDENT}\s*\("));
        if call_inside.search(sub, 0).is_some() {
            continue;
        }
        return Some((lo, hi));
    }
    None
}

#[derive(Clone)]
struct CallSiteEdit {
    call_start: usize,
    replace_lo: usize,
    replace_hi: usize,
    var: String,
    staged_rhs: String,
}

fn find_self_product_in_arg(arg: &[char], var: &str) -> Option<(usize, usize)> {
    let v = regex_escape(var);
    let patterns = [
        format!(r"\(\s*\(\s*\b{v}\b\s*\*\s*\b{v}\b\s*\)\s*\*\s*\b{v}\b\s*\)"),
        format!(r"\(\s*\b{v}\b\s*\*\s*\(\s*\b{v}\b\s*\*\s*\b{v}\b\s*\)\s*\)"),
        format!(r"\(\s*\b{v}\b\s*\*\s*\b{v}\b\s*\*\s*\b{v}\b\s*\)"),
        format!(r"\b{v}\b\s*\*\s*\b{v}\b\s*\*\s*\b{v}\b"),
    ];
    for pat in &patterns {
        let r = re(pat);
        if let Some(m) = r.search(arg, 0) {
            return Some((m[0].unwrap(), m[1].unwrap()));
        }
    }
    None
}

fn regex_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn collect_edits(source: &[char], part: &View) -> Option<Vec<CallSiteEdit>> {
    let clean = &part.clean;
    let locals = f32_locals(part);
    if locals.is_empty() {
        return Some(vec![]);
    }
    let mut pairs = match brace_pairs(clean, part.opening as isize, part.end as isize)? {
        Some(p) if !p.is_empty() => p,
        _ => return Some(vec![]),
    };
    pairs.sort();
    let kwre = re(&format!(r"(?:{})\b", KEYWORDS.join("|")));
    let call_re = re(&format!(r"\s*{IDENT}\s*\("));
    let mut found = vec![];
    for (bo, bc) in pairs {
        for (start, end) in statements(clean, bo as isize + 1, bc as isize)? {
            let text = rstrip(slice(clean, start, end));
            if text.last() != Some(&';') || kwre.match_at(lstrip(text), 0).is_some() {
                continue;
            }
            let body = &text[..text.len() - 1];
            let Some(m) = call_re.match_at(body, 0) else {
                continue;
            };
            let open = m[1].unwrap() - 1;
            if close_paren(body, open) != Some(rstrip(body).len()) {
                continue;
            }
            let lead = text.len() - lstrip(text).len();
            let call_start = start + lead;
            let args_at = start + open + 1;
            let args = slice(clean, args_at, start + rstrip(body).len() - 1);
            let args_str = st(args);

            for (a, b) in split_args(args) {
                let raw = slice(source, args_at + a, args_at + b);
                // 1. Self-product of an existing `f32` local that is dead after this call.
                for var in &locals {
                    if !word_in(var, &st(raw)) {
                        continue;
                    }
                    if !is_dead_after(clean, end, part.end, var) {
                        continue;
                    }
                    if let Some((lo, hi)) = find_self_product_in_arg(raw, var) {
                        let expr_str = st(&raw[lo..hi]);
                        let staged_rhs = unwrap_outer_parens(&expr_str).to_string();
                        found.push(CallSiteEdit {
                            call_start,
                            replace_lo: args_at + a + lo,
                            replace_hi: args_at + a + hi,
                            var: var.clone(),
                            staged_rhs,
                        });
                    }
                }
                // 2. Inline `*(f32 *)...` load inside a call argument staged into a dead `f32` local
                //    not referenced by this call's arguments.
                if let Some((lo, hi)) = find_f32_deref_in_arg(raw) {
                    let expr_str = st(&raw[lo..hi]);
                    let staged_rhs = unwrap_outer_parens(&expr_str).to_string();
                    for var in &locals {
                        if word_in(var, &args_str) {
                            continue;
                        }
                        if !is_dead_after(clean, end, part.end, var) {
                            continue;
                        }
                        found.push(CallSiteEdit {
                            call_start,
                            replace_lo: args_at + a + lo,
                            replace_hi: args_at + a + hi,
                            var: var.clone(),
                            staged_rhs: staged_rhs.clone(),
                        });
                    }
                }
            }
        }
    }
    Some(found)
}

fn apply_edits(source: &[char], chosen: &[&CallSiteEdit]) -> Text {
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for e in chosen {
        let line = (rfind_char(source, '\n', e.call_start) + 1) as usize;
        let seg = slice(source, line, e.call_start);
        let indent = if strip(seg).is_empty() {
            st(seg)
        } else {
            "    ".to_string()
        };
        let prefix = format!("{} = {};\n{indent}", e.var, e.staged_rhs);
        edits.push((e.call_start, e.call_start, cs(&prefix)));
        edits.push((e.replace_lo, e.replace_hi, cs(&e.var)));
    }
    edit(source, &edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some(found) = collect_edits(source, &part) else {
        return vec![];
    };
    if found.is_empty() {
        return vec![];
    }
    let mut out: Vec<Text> = vec![];
    // Individual edits first.
    for e in &found {
        let t = apply_edits(source, &[e]);
        if t != source && !out.contains(&t) {
            out.push(t);
            if out.len() >= LIMIT {
                break;
            }
        }
    }
    // Combined edit across distinct call sites (using the first candidate per call site).
    if out.len() < LIMIT {
        let mut per_call: Vec<&CallSiteEdit> = vec![];
        for e in &found {
            if !per_call.iter().any(|p| p.call_start == e.call_start) {
                per_call.push(e);
            }
        }
        if per_call.len() > 1 {
            let t = apply_edits(source, &per_call);
            if t != source && !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "f32_call_arg_local_reuse.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(_, t)| st(&t))
            .collect()
    }

    #[test]
    fn stages_cube_and_call_arg_load_into_dead_f32_local() {
        let src = "\
void func_802AFFF8(void *, f32);
void func_8021CEF8(s32, s32, f64, s32);
s32 func_803015A8(void *arg0_in, f32 arg1) {
    f32 var_fv0;
    s8 *p;

    var_fv0 = arg1 * 0.5f;
    func_8021CEF8(4, 3, (f64) (0.9959f - ((var_fv0 * var_fv0) * var_fv0)), 0);
    p = *((s8 **) (((s8 *) arg0_in) + 0x14));
    var_fv0 = *((f32 *) (p + 0x32AC));
    *((f32 *) (p + 0x840)) = var_fv0 - arg1;
    func_802AFFF8(*((void **) (((s8 *) arg0_in) + 0x14)), (*((f32 *) ((*((s8 **) (((s8 *) arg0_in) + 0x14))) + 0x32AC))) + 240.0f);
    return 1;
}
";
        let out = run(src, "func_803015A8");
        assert_eq!(out.len(), 3, "{out:?}");
        // Single cube edit
        assert!(out[0].contains("    var_fv0 = (var_fv0 * var_fv0) * var_fv0;\n    func_8021CEF8(4, 3, (f64) (0.9959f - var_fv0), 0);"), "{}", out[0]);
        // Single call-arg load edit
        assert!(out[1].contains("    var_fv0 = *((f32 *) ((*((s8 **) (((s8 *) arg0_in) + 0x14))) + 0x32AC));\n    func_802AFFF8(*((void **) (((s8 *) arg0_in) + 0x14)), var_fv0 + 240.0f);"), "{}", out[1]);
        // Combined edit
        assert!(out[2].contains("    var_fv0 = (var_fv0 * var_fv0) * var_fv0;\n    func_8021CEF8(4, 3, (f64) (0.9959f - var_fv0), 0);"), "{}", out[2]);
        assert!(out[2].contains("    var_fv0 = *((f32 *) ((*((s8 **) (((s8 *) arg0_in) + 0x14))) + 0x32AC));\n    func_802AFFF8(*((void **) (((s8 *) arg0_in) + 0x14)), var_fv0 + 240.0f);"), "{}", out[2]);
    }

    #[test]
    fn skips_address_taken_f32_locals() {
        let src = "\
void g(s32);
void h(void *, f32);
void f(void *p) {
    f32 sp3C;
    f32 var_fv0;
    g((s32) (&sp3C));
    var_fv0 = sp3C * 0.5f;
    h(p, (*(f32 *) ((s8 *) p + 0x10)) + 1.0f);
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("    var_fv0 = *(f32 *) ((s8 *) p + 0x10);\n    h(p, var_fv0 + 1.0f);"), "{}", out[0]);
        assert!(!out[0].contains("sp3C = "), "{}", out[0]);
    }

    #[test]
    fn skips_when_f32_local_is_live_after_call() {
        let src = "\
void g(f64);
f32 f(f32 x) {
    f32 v;
    v = x;
    g((f64) (1.0f - ((v * v) * v)));
    return v;
}
";
        assert!(run(src, "f").is_empty());
    }
}
