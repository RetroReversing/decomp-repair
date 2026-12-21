//! Rust-only repair: convert m2c's guarded `for (;;)` pointer-walk search loops
//! into counted `for (i = 0; i < bound; i++)` indexed array loops, and hoist
//! repeated loop-invariant setup expressions (such as `mask = arg1 & 0xFFFFFF;`)
//! to the top of the function body.
//!
//! Hypothesis (observed on `ido-7.1 -O2 -mips2` without compiler source):
//! - m2c (and search drafts) emit counted search loops over a struct array as:
//!   ```c
//!   n = *(s32 *)((u8 *)arg0 + 0x300);
//!   i = 0;
//!   if (n > 0) {
//!       mask = arg1 & 0xFFFFFF;
//!       p = arg0;
//!       for (;;) {
//!           i = i + 1;
//!           if (mask == *(s32 *)((u8 *)p + 0x290)) {
//!               found = 1;
//!               *(s32 *)((u8 *)arg0 + 0x374) = arg1;
//!           } else {
//!               p = (u8 *)p + 4;
//!               if (i < n) {
//!                   continue;
//!               }
//!           }
//!           break;
//!       }
//!   }
//!   ```
//! - Keeping `n` in a local variable and walking `p` manually gives IDO uopt
//!   different register-coloring order (`n` in `$v0`, `mask` in `$a3`) and
//!   reorders the second loop's preheader.
//! - Rewriting the loops to `for (i = 0; i < *(s32 *)((u8 *)arg0 + 0x300); i++)`
//!   with `((s32 *)((u8 *)arg0 + 0x290))[i]` drops `aero-fighters-assaul/func_803120FC`
//!   from 425 to 70, and combining that with hoisting `mask = arg1 & 0xFFFFFF;`
//!   to function entry (which is worse alone at 560) reaches 0 in one step.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "guarded_walk_for_hoist";
const ID: &str = r"[A-Za-z_]\w*";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn push_unique(out: &mut Vec<(Text, Text)>, cand: Text, source: &[char]) {
    if cand != source && !out.iter().any(|(_, existing)| existing == &cand) {
        out.push((cs(FAMILY), cand));
    }
}

fn matching_delim(clean: &[char], open: usize, open_ch: char, close_ch: char) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in clean.iter().enumerate().skip(open) {
        if c == open_ch {
            depth += 1;
        } else if c == close_ch {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

fn skip_ws(t: &[char], mut k: usize) -> usize {
    while k < t.len() && t[k].is_whitespace() {
        k += 1;
    }
    k
}

fn regex_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if !(c.is_alphanumeric() || c == '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn has_word(text: &str, ident: &str) -> bool {
    let pat = format!(r"(?<![\w.>]){}(?!\w)", regex_escape(ident));
    let chars = cs(text);
    !finditer(&re(&pat), &chars, 0, chars.len()).is_empty()
}

fn parse_int(s: &str) -> Option<usize> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<usize>().ok()
    }
}

fn size_of_type(ty: &str) -> Option<usize> {
    let norm = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    match norm.as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => Some(1),
        "s16" | "u16" | "short" | "unsigned short" => Some(2),
        "s32" | "u32" | "int" | "unsigned int" | "unsigned" | "f32" | "float" | "long" => Some(4),
        "s64" | "u64" | "f64" | "double" | "long long" => Some(8),
        t if t.ends_with('*') => Some(4),
        _ => None,
    }
}

fn line_indent(t: &[char], pos: usize) -> String {
    let mut line_start = pos;
    while line_start > 0 && t[line_start - 1] != '\n' {
        line_start -= 1;
    }
    let mut ind = String::new();
    let mut k = line_start;
    while k < t.len() && (t[k] == ' ' || t[k] == '\t') {
        ind.push(t[k]);
        k += 1;
    }
    ind
}

#[derive(Clone)]
struct WalkLoop {
    /// Start of the full region to replace (including `n = ...;` / `i = 0;` if preceding).
    full_start: usize,
    /// Start of `i = 0;` or `if (bound > 0)` (excluding `n = ...;`, for the keep-`n` variant).
    after_n_start: usize,
    /// End of the closing `}` of `if (bound > 0) { ... }`.
    full_end: usize,
    indent: String,
    counter: String,
    bound_var: String,
    bound_expr: Option<String>,
    /// Optional invariant setup `(var, expr)` found inside the guard before `for (;;)`.
    invariant: Option<(String, String)>,
    cond_indexed: String,
    then_indexed: String,
}

fn rewrite_cursor_derefs(text: &str, cursor: &str, base: &str, stride: usize) -> Option<String> {
    let cur_esc = regex_escape(cursor);
    let chars = cs(text);
    let mut edits: Vec<(usize, usize, Text)> = Vec::new();

    // Form 1: `*(T *)((u8 *)p + OFF)` (or s8*, char*)
    let offset_re = re(&format!(
        r"\*\s*\(\s*([^()*;]+?)\s*\*\s*\)\s*\(\s*\(\s*(?:u8|s8|char|unsigned\s+char|signed\s+char)\s*\*\s*\)\s*{cur_esc}\s*\+\s*([^()]+?)\s*\)"
    ));
    for m in finditer(&offset_re, &chars, 0, chars.len()) {
        let (ms, me) = span(&m, 0);
        let ty = st(&chars[m[2]?..m[3]?]).trim().to_string();
        let off = st(&chars[m[4]?..m[5]?]).trim().to_string();
        if size_of_type(&ty) != Some(stride) {
            return None;
        }
        let repl = format!("(({ty} *)((u8 *){base} + {off}))[__IDX__]");
        edits.push((ms, me, cs(&repl)));
    }

    // Form 2: `*(T *)p`
    let direct_re = re(&format!(
        r"\*\s*\(\s*([^()*;]+?)\s*\*\s*\)\s*{cur_esc}(?!\w)"
    ));
    for m in finditer(&direct_re, &chars, 0, chars.len()) {
        let (ms, me) = span(&m, 0);
        if edits.iter().any(|(s, e, _)| ms < *e && *s < me) {
            continue;
        }
        let ty = st(&chars[m[2]?..m[3]?]).trim().to_string();
        if size_of_type(&ty) != Some(stride) {
            return None;
        }
        let repl = format!("(({ty} *){base})[__IDX__]");
        edits.push((ms, me, cs(&repl)));
    }

    if edits.is_empty() {
        return None;
    }

    edits.sort_by_key(|(s, _, _)| *s);
    let rewritten = st(&edit(&chars, &edits));
    if has_word(&rewritten, cursor) {
        return None;
    }
    Some(rewritten)
}

/// Look backwards from `pos` in `clean` for simple assignment statements `lhs = rhs;`
/// belonging to the same block (no `{` or `}` crossed).
fn scan_preceding_assigns(clean: &[char], body_start: usize, pos: usize) -> Vec<(usize, usize, String, String)> {
    let mut out = Vec::new();
    let mut end = pos;
    for _ in 0..2 {
        while end > body_start && clean[end - 1].is_whitespace() {
            end -= 1;
        }
        if end <= body_start || clean[end - 1] != ';' {
            break;
        }
        let semi = end - 1;
        let mut start = semi;
        let mut paren = 0i32;
        while start > body_start {
            let c = clean[start - 1];
            if c == ')' {
                paren += 1;
            } else if c == '(' {
                paren -= 1;
            } else if paren == 0 && (c == ';' || c == '{' || c == '}') {
                break;
            }
            start -= 1;
        }
        let stmt_start = skip_ws(clean, start);
        let stmt_str = st(&clean[stmt_start..semi]);
        let assign_re = re(&format!(r"^({ID})\s*=\s*(.+)$"));
        let stmt_chars = cs(&stmt_str);
        if let Some(m) = assign_re.match_at(&stmt_chars, 0) {
            if let (Some(ls), Some(le), Some(rs), Some(re_end)) = (m[2], m[3], m[4], m[5]) {
                let lhs = st(&stmt_chars[ls..le]);
                let rhs = st(&stmt_chars[rs..re_end]).trim().to_string();
                out.push((stmt_start, end, lhs, rhs));
                end = stmt_start;
                continue;
            }
        }
        break;
    }
    out
}

fn parse_walk_loop(
    text: &[char],
    clean: &[char],
    body_start: usize,
    body_end: usize,
    g: &[Option<usize>],
) -> Option<WalkLoop> {
    let if_start = g[0]?;
    let guard_open = g[1]? - 1;
    let bound_var = st(&clean[g[2]?..g[3]?]);
    let guard_end = matching_delim(clean, guard_open, '{', '}')?;
    if guard_end > body_end {
        return None;
    }

    // Find `for (;;)` inside the guard block.
    let for_re = re(r"\bfor\s*\(\s*;\s*;\s*\)\s*\{");
    let for_matches = finditer(&for_re, clean, guard_open + 1, guard_end - 1);
    if for_matches.len() != 1 {
        return None;
    }
    let for_start = for_matches[0][0]?;
    let for_open = for_matches[0][1]? - 1;
    let for_end = matching_delim(clean, for_open, '{', '}')?;
    if for_end >= guard_end {
        return None;
    }
    // Nothing after `for (;;) { ... }` inside the guard block.
    if !st(&clean[for_end..guard_end - 1]).trim().is_empty() {
        return None;
    }

    // Parse setup statements between guard `{` and `for (;;)`.
    let setup_text = st(&clean[guard_open + 1..for_start]);
    let assign_re = re(&format!(r"^({ID})\s*=\s*(.+)$"));
    let mut setup_assigns: Vec<(String, String)> = Vec::new();
    for raw_stmt in setup_text.split(';') {
        let s = raw_stmt.trim();
        if s.is_empty() {
            continue;
        }
        let sc = cs(s);
        let m = assign_re.match_at(&sc, 0)?;
        let lhs = st(&sc[m[2]?..m[3]?]);
        let rhs = st(&sc[m[4]?..m[5]?]).trim().to_string();
        setup_assigns.push((lhs, rhs));
    }

    // Parse `for (;;) { <counter step>; if (COND) { THEN } else { <cursor step>; if (i < bound) continue; } break; }`
    let body_pos = skip_ws(clean, for_open + 1);
    let step_re = re(&format!(
        r"(?:({ID})\s*=\s*({ID})\s*\+\s*1|({ID})\s*\+=\s*1|({ID})\s*\+\+|\+\+\s*({ID}))\s*;"
    ));
    let step_m = step_re.match_at(clean, body_pos)?;
    let counter = if let (Some(a), Some(b), Some(c), Some(d)) = (step_m[2], step_m[3], step_m[4], step_m[5]) {
        let v1 = st(&clean[a..b]);
        let v2 = st(&clean[c..d]);
        if v1 != v2 {
            return None;
        }
        v1
    } else if let (Some(a), Some(b)) = (step_m[6], step_m[7]) {
        st(&clean[a..b])
    } else if let (Some(a), Some(b)) = (step_m[8], step_m[9]) {
        st(&clean[a..b])
    } else if let (Some(a), Some(b)) = (step_m[10], step_m[11]) {
        st(&clean[a..b])
    } else {
        return None;
    };

    let inner_if_pos = skip_ws(clean, step_m[1]?);
    let inner_if_re = re(r"\bif\s*\(");
    let inner_if_m = inner_if_re.match_at(clean, inner_if_pos)?;
    let cond_open = inner_if_m[1]? - 1;
    let cond_end = matching_delim(clean, cond_open, '(', ')')?;
    let cond_raw = st(&text[cond_open + 1..cond_end - 1]);

    let then_open = skip_ws(clean, cond_end);
    if then_open >= for_end || clean[then_open] != '{' {
        return None;
    }
    let then_end = matching_delim(clean, then_open, '{', '}')?;
    let then_raw = st(&text[then_open + 1..then_end - 1]);

    let else_pos = skip_ws(clean, then_end);
    let else_re = re(r"\belse\s*\{");
    let else_m = else_re.match_at(clean, else_pos)?;
    let else_open = else_m[1]? - 1;
    let else_end = matching_delim(clean, else_open, '{', '}')?;
    let else_text = st(&clean[else_open + 1..else_end - 1]);

    // After `if/else`, must be `break;` and nothing else.
    let tail = st(&clean[else_end..for_end - 1]);
    let break_re = re(r"^\s*break\s*;\s*$");
    let tail_c = cs(&tail);
    break_re.match_at(&tail_c, 0)?;

    // Parse `else` body: `<cursor step>; if (counter < bound) { continue; }`
    let else_re_body = re(&format!(
        r"^\s*(?:({ID})\s*=\s*\(\s*(?:u8|s8|char|unsigned\s+char|signed\s+char)\s*\*\s*\)\s*({ID})\s*\+\s*(0[xX][0-9A-Fa-f]+|\d+)|({ID})\s*\+=\s*(0[xX][0-9A-Fa-f]+|\d+))\s*;\s*if\s*\(\s*{}\s*<\s*{}\s*\)\s*(?:\{{\s*continue\s*;\s*\}}|continue\s*;)\s*$",
        regex_escape(&counter),
        regex_escape(&bound_var),
    ));
    let else_c = cs(&else_text);
    let em = else_re_body.match_at(&else_c, 0)?;
    let (cursor, stride) = if let (Some(a), Some(b), Some(c), Some(d), Some(s1), Some(s2)) =
        (em[2], em[3], em[4], em[5], em[6], em[7])
    {
        let p1 = st(&else_c[a..b]);
        let p2 = st(&else_c[c..d]);
        if p1 != p2 {
            return None;
        }
        (p1, parse_int(&st(&else_c[s1..s2]))?)
    } else if let (Some(a), Some(b), Some(s1), Some(s2)) = (em[8], em[9], em[10], em[11]) {
        (st(&else_c[a..b]), parse_int(&st(&else_c[s1..s2]))?)
    } else {
        return None;
    };

    if cursor == counter || cursor == bound_var || counter == bound_var {
        return None;
    }

    // Match setup statements inside guard: find `cursor = base;`, optional `counter = 0;`, optional `inv = expr;`.
    let mut base_expr: Option<String> = None;
    let mut counter_zero_in_guard = false;
    let mut invariant: Option<(String, String)> = None;
    for (lhs, rhs) in &setup_assigns {
        if lhs == &cursor && base_expr.is_none() {
            base_expr = Some(rhs.clone());
        } else if lhs == &counter && rhs == "0" {
            counter_zero_in_guard = true;
        } else if invariant.is_none() && !has_word(rhs, &cursor) && !has_word(rhs, &counter) {
            invariant = Some((lhs.clone(), rhs.clone()));
        } else {
            return None;
        }
    }
    let base = base_expr?;

    // Scan preceding statements for `i = 0;` and optional `n = BOUND_EXPR;`.
    let prev = scan_preceding_assigns(clean, body_start, if_start);
    let mut counter_zero_found = counter_zero_in_guard;
    let mut bound_expr: Option<String> = None;
    let mut full_start = if_start;
    let mut after_n_start = if_start;

    for (s_start, _s_end, lhs, rhs) in &prev {
        if lhs == &counter && rhs == "0" && !counter_zero_found {
            counter_zero_found = true;
            full_start = *s_start;
            if bound_expr.is_none() {
                after_n_start = *s_start;
            }
        } else if lhs == &bound_var && bound_expr.is_none() {
            bound_expr = Some(rhs.clone());
            full_start = *s_start;
        } else {
            break;
        }
    }

    if !counter_zero_found {
        return None;
    }

    // Rewrite cursor derefs in `cond_raw` and `then_raw`.
    let cond_rew = rewrite_cursor_derefs(&cond_raw, &cursor, &base, stride)?;
    let then_rew = if has_word(&then_raw, &cursor) {
        rewrite_cursor_derefs(&then_raw, &cursor, &base, stride)?
    } else {
        then_raw.clone()
    };

    let cond_indexed = cond_rew.replace("__IDX__", &counter);
    let then_indexed = then_rew.replace("__IDX__", &counter);

    let indent = line_indent(text, full_start);

    Some(WalkLoop {
        full_start,
        after_n_start,
        full_end: guard_end,
        indent,
        counter,
        bound_var,
        bound_expr,
        invariant,
        cond_indexed,
        then_indexed,
    })
}

fn format_for_loop(wl: &WalkLoop, inline_bound: bool, keep_invariant: bool) -> String {
    let ind = &wl.indent;
    let bound = if inline_bound {
        wl.bound_expr.as_deref().unwrap_or(&wl.bound_var)
    } else {
        &wl.bound_var
    };
    let mut out = String::new();
    out.push_str(&format!(
        "for ({c} = 0; {c} < {bound}; {c}++) {{\n",
        c = wl.counter
    ));
    if keep_invariant {
        if let Some((var, expr)) = &wl.invariant {
            out.push_str(&format!("{ind}    {var} = {expr};\n"));
        }
    }
    out.push_str(&format!("{ind}    if ({}) {{\n", wl.cond_indexed.trim()));
    for line in wl.then_indexed.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            out.push_str(&format!("{ind}        {trimmed}\n"));
        }
    }
    out.push_str(&format!("{ind}        break;\n"));
    out.push_str(&format!("{ind}    }}\n"));
    out.push_str(&format!("{ind}}}"));
    out
}

/// Find the insertion point right after C89 local declarations at the top of the function body.
fn first_exec_stmt_pos(clean: &[char], body_start: usize, body_end: usize) -> Option<usize> {
    let mut pos = skip_ws(clean, body_start);
    let decl_re = re(r"^(?:const\s+|volatile\s+|register\s+|unsigned\s+|signed\s+|struct\s+|enum\s+|union\s+)*[A-Za-z_]\w*(?:\s+\*+|\s+[A-Za-z_]\w*|\s*\*+\s*[A-Za-z_]\w*)(?:\s*\[[^\]]*\])*\s*;\s*$");
    let kw_re = re(r"^(?:return|if|for|while|do|switch|goto|break|continue)\b");

    while pos < body_end {
        let mut semi = pos;
        let mut found_semi = false;
        while semi < body_end {
            let c = clean[semi];
            if c == ';' {
                found_semi = true;
                break;
            }
            if c == '{' || c == '}' {
                break;
            }
            semi += 1;
        }
        if !found_semi {
            return Some(pos);
        }
        let stmt = st(&clean[pos..=semi]);
        let sc = cs(&stmt);
        if stmt.contains('=') || stmt.contains('(') || kw_re.match_at(&sc, 0).is_some() {
            return Some(pos);
        }
        if decl_re.match_at(&sc, 0).is_some() {
            pos = skip_ws(clean, semi + 1);
            continue;
        }
        return Some(pos);
    }
    None
}

/// Replace parenthesized occurrences of `expr` (e.g. `(arg1 & 0xFFFFFF)`) with `var`.
fn replace_paren_expr(text: &str, expr: &str, var: &str) -> String {
    let tokens: Vec<String> = expr
        .split_whitespace()
        .map(regex_escape)
        .collect();
    if tokens.is_empty() {
        return text.to_string();
    }
    let pat = format!(r"\(\s*{}\s*\)", tokens.join(r"\s+"));
    let chars = cs(text);
    let mut edits: Vec<(usize, usize, Text)> = Vec::new();
    for m in finditer(&re(&pat), &chars, 0, chars.len()) {
        let (ms, me) = span(&m, 0);
        edits.push((ms, me, cs(var)));
    }
    if edits.is_empty() {
        text.to_string()
    } else {
        st(&edit(&chars, &edits))
    }
}

fn build_candidate(
    source: &[char],
    clean: &[char],
    body_start: usize,
    body_end: usize,
    loops: &[WalkLoop],
    inline_bound: bool,
    hoist_inv: Option<&(String, String)>,
) -> Option<Text> {
    let mut edits: Vec<(usize, usize, Text)> = Vec::new();

    if let Some((var, expr)) = hoist_inv {
        let insert_pos = first_exec_stmt_pos(clean, body_start, body_end)?;
        // Don't hoist if the first loop already starts at insert_pos and has no earlier statements.
        let ind = line_indent(source, insert_pos);
        let hoist_line = format!("{var} = {expr};\n{ind}");
        edits.push((insert_pos, insert_pos, cs(&hoist_line)));
    }

    for wl in loops {
        let start = if inline_bound { wl.full_start } else { wl.after_n_start };
        let keep_inv = hoist_inv.is_none();
        let repl = format_for_loop(wl, inline_bound, keep_inv);
        edits.push((start, wl.full_end, cs(&repl)));
    }

    edits.sort_by_key(|(s, e, _)| (*s, *e));
    if edits.windows(2).any(|w| w[0].1 > w[1].0) {
        return None;
    }

    let mut result = st(&edit(source, &edits));

    // If hoisting an invariant `var = expr;`, also replace raw `(expr)` in the function body.
    if let Some((var, expr)) = hoist_inv {
        let res_chars = cs(&result);
        // Only replace inside the function body after the hoisted assignment.
        let needle = format!("{var} = {expr};");
        if let Some(hoist_idx) = result.find(&needle) {
            let after_hoist = hoist_idx + needle.len();
            let prefix = &result[..after_hoist];
            let suffix = &result[after_hoist..];
            let replaced_suffix = replace_paren_expr(suffix, expr, var);
            result = format!("{prefix}{replaced_suffix}");
        } else {
            let _ = res_chars;
        }
    }

    Some(cs(&result))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body_start = part.opening + 1;
    let body_end = part.end - 1;
    let clean = &part.clean;

    let guard_re = re(&format!(r"\bif\s*\(\s*({ID})\s*(?:>|!=)\s*0\s*\)\s*\{{"));
    let mut loops: Vec<WalkLoop> = Vec::new();
    for g in finditer(&guard_re, clean, body_start, body_end) {
        if let Some(wl) = parse_walk_loop(source, clean, body_start, body_end, &g) {
            if loops.last().is_none_or(|prev| prev.full_end <= wl.full_start) {
                loops.push(wl);
            }
        }
    }

    if loops.is_empty() {
        return vec![];
    }

    // Check if all loops that have an invariant share the same `(var, expr)`.
    let shared_inv: Option<(String, String)> = {
        let invs: Vec<&(String, String)> = loops.iter().filter_map(|l| l.invariant.as_ref()).collect();
        if !invs.is_empty() && invs.iter().all(|x| *x == invs[0]) {
            Some(invs[0].clone())
        } else {
            None
        }
    };

    let any_bound_expr = loops.iter().any(|l| l.bound_expr.is_some());
    let mut out: Vec<(Text, Text)> = Vec::new();

    // 1. Combined: counted `for` loops (inlining `n`) + hoisted invariant `mask = expr;`
    if let Some(ref inv) = shared_inv {
        if let Some(cand) = build_candidate(source, clean, body_start, body_end, &loops, true, Some(inv)) {
            push_unique(&mut out, cand, source);
        }
    }

    // 2. Counted `for` loops (inlining `n`), keeping invariant local inside loop.
    if let Some(cand) = build_candidate(source, clean, body_start, body_end, &loops, true, None) {
        push_unique(&mut out, cand, source);
    }

    // 3. Same with `n` kept as a local (if any loop had `n = BOUND_EXPR;`).
    if any_bound_expr {
        if let Some(ref inv) = shared_inv {
            if let Some(cand) = build_candidate(source, clean, body_start, body_end, &loops, false, Some(inv)) {
                push_unique(&mut out, cand, source);
            }
        }
        if let Some(cand) = build_candidate(source, clean, body_start, body_end, &loops, false, None) {
            push_unique(&mut out, cand, source);
        }
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_walk_for_hoist.variants" => {
            let out = variants(&text(args[0]), &text(args[1]));
            Some(list(&out, |(family, source)| {
                tuple(&[s(family), s(source)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_two_guarded_walks_and_hoists_mask() {
        let before = "\
s32 func_803120FC(void *arg0, s32 arg1)
{
    s32 n;
    s32 i;
    s32 found;
    s32 mask;
    void *p;

    found = 0;
    n = *(s32 *)((u8 *)arg0 + 0x300);
    i = 0;
    if (n > 0) {
        mask = arg1 & 0xFFFFFF;
        p = arg0;
        for (;;) {
            i = i + 1;
            if (mask == *(s32 *)((u8 *)p + 0x290)) {
                found = 1;
                *(s32 *)((u8 *)arg0 + 0x374) = arg1;
            } else {
                p = (u8 *)p + 4;
                if (i < n) {
                    continue;
                }
            }
            break;
        }
    }
    if (found == 0 && (arg1 & 0xFFFFFF) == *(s32 *)((u8 *)arg0 + 0x280)) {
        *(s32 *)((u8 *)arg0 + 0x374) = arg1;
        found = 1;
    }
    if (found == 0) {
        n = *(s32 *)((u8 *)arg0 + 0x370);
        i = 0;
        if (n > 0) {
            mask = arg1 & 0xFFFFFF;
            p = arg0;
            for (;;) {
                i = i + 1;
                if (mask == *(s32 *)((u8 *)p + 0x304)) {
                    *(s32 *)((u8 *)arg0 + 0x374) = arg1;
                    found = 1;
                } else {
                    p = (u8 *)p + 4;
                    if (i < n) {
                        continue;
                    }
                }
                break;
            }
        }
    }
    return found & 0xFF;
}
";
        let out = variants(&cs(before), &cs("func_803120FC"));
        assert!(!out.is_empty(), "expected variants");
        let first: String = out[0].1.iter().collect();
        assert_eq!(out[0].0, cs(FAMILY));
        assert!(
            first.contains("mask = arg1 & 0xFFFFFF;\n    found = 0;"),
            "expected hoisted mask at entry:\n{first}"
        );
        assert!(
            first.contains("for (i = 0; i < *(s32 *)((u8 *)arg0 + 0x300); i++)"),
            "expected first counted for loop:\n{first}"
        );
        assert!(
            first.contains("((s32 *)((u8 *)arg0 + 0x290))[i]"),
            "expected indexed first array:\n{first}"
        );
        assert!(
            first.contains("if (found == 0 && mask == *(s32 *)((u8 *)arg0 + 0x280))"),
            "expected middle raw mask replaced:\n{first}"
        );
        assert!(
            first.contains("for (i = 0; i < *(s32 *)((u8 *)arg0 + 0x370); i++)"),
            "expected second counted for loop:\n{first}"
        );
        assert!(
            first.contains("((s32 *)((u8 *)arg0 + 0x304))[i]"),
            "expected indexed second array:\n{first}"
        );
        assert!(
            out.len() >= 2,
            "expected both hoisted and non-hoisted variants"
        );
    }

    #[test]
    fn rewrites_single_loop_without_invariant() {
        let before = "\
s32 search(void *arg0, s32 key) {
    s32 n;
    s32 i;
    void *p;

    n = *(s32 *)((u8 *)arg0 + 0x10);
    i = 0;
    if (n > 0) {
        p = arg0;
        for (;;) {
            i++;
            if (key == *(s32 *)((u8 *)p + 0x20)) {
                return i;
            } else {
                p += 4;
                if (i < n) continue;
            }
            break;
        }
    }
    return 0;
}
";
        let out = variants(&cs(before), &cs("search"));
        assert!(!out.is_empty(), "expected variant for single loop");
        let first: String = out[0].1.iter().collect();
        assert!(
            first.contains("for (i = 0; i < *(s32 *)((u8 *)arg0 + 0x10); i++)"),
            "expected counted for loop:\n{first}"
        );
        assert!(
            first.contains("if (key == ((s32 *)((u8 *)arg0 + 0x20))[i])"),
            "expected indexed access:\n{first}"
        );
    }

    #[test]
    fn ignores_mismatched_stride_or_plain_for() {
        let src = "\
s32 f(void *arg0, s32 key) {
    s32 n = *(s32 *)((u8 *)arg0 + 0x10);
    s32 i = 0;
    void *p;
    if (n > 0) {
        p = arg0;
        for (;;) {
            i++;
            if (key == *(s16 *)((u8 *)p + 0x20)) {
                return 1;
            } else {
                p = (u8 *)p + 4;
                if (i < n) {
                    continue;
                }
            }
            break;
        }
    }
    return 0;
}
";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
