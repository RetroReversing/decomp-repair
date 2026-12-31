//! Stage a dead `f32` local's self-product subexpression (`(v * v) * v`, `v * v`) or an inline
//! `*(f32 *)...` load inside a call argument back into that existing `f32` local right before
//! the call. Whole pure float arguments can also reuse a previously unused scalar (including
//! comma declarations), after checking local arithmetic macro expansions and the explicit ABI.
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

// Whole-argument binding needs scoped declaration/use facts and types after expanding local
// arithmetic macros; a textual rule cannot establish those facts. Keep this separate from
// the older subexpression shapes, whose candidate order is part of their regression cases.
#[derive(Clone)]
struct ArithmeticMacro {
    name: String,
    params: Option<Vec<String>>,
    body: String,
}

fn arithmetic_macros(clean: &[char], opening: usize) -> Option<Vec<ArithmeticMacro>> {
    let mut out = vec![];
    for (at, line) in st(clean).split_inclusive('\n').scan(0, |at, line| {
        let old = *at;
        *at += line.chars().count();
        Some((old, line.to_string()))
    }) {
        let line = line.trim();
        if !line.starts_with('#') { continue; }
        // Conditional definitions, includes, redefinitions and token operations need a real
        // preprocessor. Decline the whole extension rather than guess which definition applies.
        if at >= opening || line[1..].contains('#') { return None; }
        let rest = line[1..].trim_start().strip_prefix("define")?;
        if !rest.starts_with(char::is_whitespace) { return None; }
        let rest = rest.trim_start();
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
        let name = rest[..end].to_string();
        if name.is_empty() || out.iter().any(|m: &ArithmeticMacro| m.name == name) { return None; }
        let mut tail = &rest[end..];
        let params = if tail.starts_with('(') {
            let end = tail.find(')')?;
            let names: Vec<String> = tail[1..end].split(',').map(|s| s.trim().to_string()).collect();
            if names.iter().any(|n| n.is_empty() || !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) { return None; }
            let distinct: std::collections::BTreeSet<_> = names.iter().collect();
            if distinct.len() != names.len() { return None; }
            tail = &tail[end + 1..];
            Some(names)
        } else { None };
        if tail.contains(['\\', '#'].as_slice()) || tail.trim().is_empty() { return None; }
        out.push(ArithmeticMacro { name, params, body: tail.trim().to_string() });
    }
    Some(out)
}

fn bounded_expansion(text: &[char], edits: &[(usize, usize, Text)]) -> Option<Text> {
    let mut size = text.len();
    for (a, b, replacement) in edits {
        size = size.checked_sub(b - a)?.checked_add(replacement.len())?;
        if size > 32768 { return None; }
    }
    Some(edit(text, edits))
}

/// Bounded token substitution preserves the macro's own parentheses and argument spelling.
/// The expanded result is inspected only; emitted C retains the original expression.
fn expand_arithmetic(text: &str, macros: &[ArithmeticMacro], disabled: &[String], depth: usize) -> Option<String> {
    if depth > 20 || text.len() > 32768 { return None; }
    let chars = cs(text);
    let ident = re(IDENT);
    let mut edits = vec![];
    let mut through = 0;
    for hit in ident.find_all(&chars) {
        let (a, b) = (hit[0]?, hit[1]?);
        if a < through { continue; }
        let name = st(&chars[a..b]);
        // A macro's own name is disabled while rescanning its replacement. This matters
        // for common object aliases such as `#define active (state.active)`.
        if disabled.contains(&name) { continue; }
        let Some(mac) = macros.iter().find(|m| m.name == name) else { continue; };
        // A field token is never a macro invocation in supported sources: the C preprocessor
        // would expand it too, so reject such collisions instead of treating it as a field.
        if a > 0 && matches!(chars[a - 1], '.' | '>') { return None; }
        let (end, replacement) = if let Some(params) = &mac.params {
            let open = (b..chars.len()).find(|&i| !chars[i].is_whitespace())?;
            if chars[open] != '(' { return None; }
            let end = close_paren(&chars, open)?;
            let inner = &chars[open + 1..end - 1];
            let args = split_args(inner);
            if args.len() != params.len() { return None; }
            let body = cs(&mac.body);
            let mut replacements = vec![];
            for word in ident.find_all(&body) {
                let (x, y) = (word[0]?, word[1]?);
                if let Some(i) = params.iter().position(|p| *p == st(&body[x..y])) {
                    replacements.push((x, y, inner[args[i].0..args[i].1].to_vec()));
                }
            }
            (end, st(&bounded_expansion(&body, &replacements)?))
        } else { (b, mac.body.clone()) };
        let mut nested = disabled.to_vec();
        nested.push(name);
        let replacement = expand_arithmetic(&replacement, macros, &nested, depth + 1)?;
        edits.push((a, end, cs(&replacement)));
        through = end;
    }
    let expanded = st(&bounded_expansion(&chars, &edits)?);
    if expanded.len() > 32768 { None } else { Some(expanded) }
}

/// Validate every node, including both conditional arms and expressions beneath casts.
/// Replacing a conditional with its same-typed arm here only lets the shared type reader
/// type the enclosing arithmetic; the emitted expression keeps the conditional intact.
fn typed_pure_node(node: &super::expression_terms::Node, types: &super::expression_terms::Types) -> Option<super::expression_terms::Node> {
    if !["id", "num", "paren", "member", "index", "unary", "binary", "cast", "cond"].contains(&node.kind.as_str())
        || node.kind == "unary" && ["++", "--"].contains(&node.op.as_str()) { return None; }
    let mut node = node.clone();
    node.kids = node.kids.iter().map(|n| typed_pure_node(n, types)).collect::<Option<Vec<_>>>()?;
    if node.kind == "cond" {
        let yes = types.of(&node.kids[1]).ok()??;
        let no = types.of(&node.kids[2]).ok()??;
        if yes.kind != no.kind || yes.bits != no.bits || yes.target != no.target { return None; }
        return Some(node.kids[1].clone());
    }
    types.of(&node).ok()??;
    Some(node)
}

#[allow(dead_code)] // Retained for complete-context restoration, deliberately not dispatched.
fn whole_argument_variants(source: &[char], name: &[char], part: &View) -> Vec<Text> {
    crate::index::cached(source, &format!("f32_call_arg_local_reuse.whole\0{}", st(name)), || {
        let clean = &part.clean;
        // Qualifiers can hide in typedefs, record members, pointer bases and macro bodies.
        // A file-wide refusal is conservative and also covers atomics, whose reads are effects.
        if re(r"\b(?:volatile|_Atomic|atomic_\w*|__atomic\w*|__sync\w*|asm|__asm__|setjmp|longjmp)\b").search(clean, 0).is_some() { return vec![]; }
        if re(r"\b(?:typedef|struct|union|enum)\b").search(part.body(), 0).is_some() { return vec![]; }
        let Some(macros) = arithmetic_macros(clean, part.opening) else { return vec![]; };
        let Some(stmts) = statements(clean, part.opening as isize + 1, part.end as isize - 1) else { return vec![]; };
        let decl = re(&format!(r"^(?:float|f32)\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;$"));
        let mut locals = vec![];
        for &(a, b) in &stmts {
            let Some(hit) = decl.search(strip(&clean[a..b]), 0) else { continue; };
            let text = strip(&clean[a..b]);
            for local in st(group(text, &hit, 1)).split(',').map(str::trim) {
                let words = re(&format!(r"\b{}\b", regex_escape(local))).find_all(part.body());
                // Exactly one mention proves no read, write, shadow, address escape or live
                // value. Hidden mentions in macro definitions must be excluded separately.
                if words.len() == 1 && !macros.iter().any(|m| m.name == local || word_in(local, &m.body)) {
                    locals.push((a, local.to_string()));
                }
            }
        }
        if locals.is_empty() { return vec![]; }
        // The shared reader tracks each record's fields but does not give typedef-defined
        // records a scalar base type. Supply equivalent forward typedefs to its type-only
        // context, derived from actual definitions, so pointers through those records can
        // be validated. Nothing is added to the proposed C.
        let records = re(&format!(r"\btypedef\s+struct\s*(?:{IDENT}\s*)?\{{[^{{}}]*\}}\s*({IDENT})\s*;"));
        let mut header = String::new();
        let mut aliases = std::collections::BTreeSet::new();
        for hit in records.find_all(clean) {
            let alias = st(group(clean, &hit, 1));
            if !aliases.insert(alias.clone()) { return vec![]; }
            header.push_str(&format!("typedef struct {alias} {alias};\n"));
        }
        let types = super::expression_terms::Types::new(source, name, &cs(&header));
        if !types.ok { return vec![]; }
        // A macro may redefine a type token before the compiler sees a declaration.
        if macros.iter().any(|m| types.typedefs.contains_key(&m.name) || ["float", "double", "const", "struct", "extern"].contains(&m.name.as_str())) { return vec![]; }
        locals.retain(|(_, n)| types.table.get(n).and_then(Option::as_ref).map_or(false, |t| t.kind == "float" && t.bits == 32));
        let typenames = types.typedefs.keys().cloned().collect();
        let call = re(&format!(r"^({IDENT})\s*\("));
        let mut out = vec![];
        for &(a, b) in &stmts {
            let text = &clean[a..b];
            let Some(hit) = call.search(text, 0) else { continue; };
            let callee = group(text, &hit, 1);
            if macros.iter().any(|m| m.name == st(callee)) { continue; }
            let open = hit[1].unwrap() - 1;
            let Some(end) = close_paren(text, open) else { continue; };
            if strip(&text[end..]) != [';'] { continue; }
            let Some((_, params)) = super::branch_call_support::prototype(clean, callee, None) else { continue; };
            let inner = &text[open + 1..end - 1];
            let spans = split_args(inner);
            if spans.len() != params.len() { continue; }
            let mut nodes = vec![];
            for &(x, y) in &spans {
                let node = expand_arithmetic(&st(&inner[x..y]), &macros, &[], 0)
                    .and_then(|s| { let s = cs(&s); super::expression_terms::parse(&s, 0, s.len(), &typenames).ok().flatten() })
                    .and_then(|n| typed_pure_node(&n, &types));
                nodes.push(node);
            }
            // Moving evaluation out of an argument list is safe only when every argument
            // has known types and no calls, writes, volatile accesses or atomic operations.
            if nodes.iter().any(Option::is_none) { continue; }
            for (i, node) in nodes.iter().enumerate() {
                let Some(ty) = node.as_ref().and_then(|n| types.of(n).ok().flatten()) else { continue; };
                if ty.kind != "float" || ty.bits != 32 || !["float", "f32"].contains(&st(strip(&params[i])).as_str()) { continue; }
                let rhs = strip(&inner[spans[i].0..spans[i].1]);
                if !rhs.iter().any(|c| "+-*/?".contains(*c)) && !rhs.contains(&'(') { continue; }
                for (decl_at, local) in &locals {
                    if *decl_at >= a { continue; }
                    let mut args: Vec<String> = spans.iter().map(|&(x,y)| st(strip(&inner[x..y]))).collect();
                    args[i] = local.clone();
                    let line = (rfind_char(source, '\n', a) + 1) as usize;
                    let indent = &source[line..a];
                    if !strip(indent).is_empty() { continue; }
                    let replacement = format!("{local} = {};\n{}{}({});", st(rhs), st(indent), st(callee), args.join(", "));
                    out.push(edit(source, &[(a, b, cs(&replacement))]));
                    if out.len() >= LIMIT { return out; }
                }
            }
        }
        out
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some(found) = collect_edits(source, &part) else {
        return vec![];
    };
    // Quarantined: whole-argument reuse cannot prove a local unused or nonvolatile from
    // source alone. Separate headers and compiler defines/preincludes can hide reads,
    // writes and qualifiers. Restore only with complete source/header/flags context and
    // context-keyed shared macro guards; retain the implementation and fixtures below.
    // The established subexpression lane remains available.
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

    const WHOLE: &str = "typedef struct Item { float values[2]; float bias; } Item;
typedef struct State { Item *current; } State;
extern State state;
extern void consume(const float *, float, const float *);
#define current (state.current)
#define pair(x,y) ((x)[0]*(y)[0]+(x)[1]*(y)[1])
#define magnitude(x) ((x) < 0.0 ? -(x) : (x))
void f(void) {
    float spare, scalar;
    consume(current->values,
            magnitude(pair(current->values,current->values)) - current->bias,
            current->values);
}
";

    #[test]
    fn retained_whole_argument_analysis_fixture_is_not_publicly_dispatched() {
        // This exercises retained implementation, not an enabled public repair.
        assert!(run(WHOLE, "f").is_empty());
        let source = cs(WHOLE);
        let part = view(&source, &cs("f")).unwrap();
        let out: Vec<String> = whole_argument_variants(&source, &cs("f"), &part).iter().map(|s| st(s)).collect();
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[1].contains("    scalar = magnitude(pair(current->values,current->values)) - current->bias;\n    consume(current->values, scalar, current->values);"), "{}", out[1]);
        assert!(run(&out[1], "f").iter().all(|s| !s.contains("scalar = scalar")));
    }

    #[test]
    fn whole_argument_declines_effects_hidden_in_macros_or_other_arguments() {
        for (from, to) in [
            ("((x)[0]*(y)[0]+(x)[1]*(y)[1])", "(side_effect(), (x)[0])"),
            ("((x)[0]*(y)[0]+(x)[1]*(y)[1])", "((x)[0]++)"),
            ("((x)[0]*(y)[0]+(x)[1]*(y)[1])", "((x)[0] = 1.0f)"),
            ("current->values);", "other());"),
            ("#define current (state.current)", "#define current (acquire())"),
        ] {
            let src = WHOLE.replace(from, to);
            assert!(run(&src, "f").is_empty(), "{src}");
        }
    }

    #[test]
    fn whole_argument_requires_float_expression_and_explicit_float_parameter() {
        for src in [
            WHOLE.replace("float, const float *", "double, const float *"),
            WHOLE.replace("float, const float *", "..."),
            WHOLE.replace("extern void consume(const float *, float, const float *);", "extern void consume();"),
            WHOLE.replace("float bias", "double bias"),
            WHOLE.replace("float bias", "Unknown bias"),
            WHOLE.replace("float spare, scalar", "double spare, scalar"),
            WHOLE.replace("float spare, scalar", "f32 spare, scalar").replace("typedef struct Item", "typedef double f32;\ntypedef struct Item"),
            WHOLE.replace("#define current", "#define float double\n#define current"),
        ] { assert!(run(&src, "f").is_empty(), "{src}"); }
    }

    #[test]
    fn whole_argument_refuses_qualifiers_redefinitions_and_hidden_local_uses() {
        for prefix in [
            "typedef volatile float Hidden;\n", "typedef _Atomic(float) Hidden;\n",
            "#undef current\n", "#if FEATURE\n", "#include <unknown.h>\n",
            "#define current other\n", "#define hidden (spare + scalar)\n",
            "#define hidden(x) x ## scalar\n",
        ] {
            assert!(run(&format!("{prefix}{WHOLE}"), "f").is_empty(), "{prefix}");
        }
        assert!(run(&WHOLE.replace("float spare, scalar;", "float spare, scalar;\n    escape(&spare, &scalar);"), "f").is_empty());
        assert!(run(&WHOLE.replace("float spare, scalar;", "float spare, scalar;\n    { float spare, scalar; }"), "f").is_empty());
        assert!(run(&WHOLE.replace("float spare, scalar;", "{ float spare, scalar; }"), "f").is_empty());
        assert!(run(&WHOLE.replace("float spare, scalar;", "typedef double Item; float spare, scalar;"), "f").is_empty());
        assert!(run(&WHOLE.replace("float spare, scalar;", "struct Item { double bias; }; float spare, scalar;"), "f").is_empty());
    }

    #[test]
    fn whole_argument_keeps_unbraced_control_statements_intact() {
        let src = WHOLE.replace("    consume(", "    if (state.item) consume(");
        assert!(run(&src, "f").is_empty());
        let src = WHOLE.replace("    consume(", "    while (state.item) consume(");
        assert!(run(&src, "f").is_empty());
    }

    #[test]
    fn quarantine_declines_hidden_header_use_even_when_header_is_not_visible() {
        // A separate header defines INIT as (spare=9.0f) and READ_SPARE as spare.
        // The public source-only signature cannot see it; no whole binding is safe to offer.
        let src = WHOLE.replace("void f(void)", "extern void observe(float);\nvoid f(void)")
            .replace("    consume(", "    INIT;\n    consume(")
            .replace("            current->values);", "            current->values);\n    observe(READ_SPARE);");
        assert!(run(&src, "f").is_empty());
        assert!(run(WHOLE, "f").is_empty());
    }

}
