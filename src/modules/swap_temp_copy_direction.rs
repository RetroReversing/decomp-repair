//! Split a 3-statement swap temporary out of a live local and reverse an upstream copy pair.
//!
//! When m2c or a search reuses a live local `A` as the temporary in a 3-statement swap
//! (`A = X; X = Y; Y = A;`), `A`'s value is clobbered across the swap and its live range ends
//! early, shifting register allocation (e.g. IDO 7.1 `-O2` on N64 floats: 35 -> 0 on a 44-insn
//! approximate-distance helper). When `A` was also produced by an immediately preceding `if/else`
//! (or assignment) and copied into a same-typed local `B` (`B = A;` or an identity-scaled form
//! such as `B = ((0, A)) * ((0, 1.0f));`), reversing the copy direction (`B` set in the `if/else`,
//! then `A = id(B);`) together with splitting the swap temporary into a fresh local `tmp` keeps
//! `A` live across the swap while placing the upstream result in `B`'s register.
use super::RustRepairMeta;
use std::collections::BTreeMap;

const FAMILY: &str = "swap_temp_copy_direction";
const LIMIT: usize = 8;

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 250,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_plain_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if is_ident_start(c) => chars.all(is_ident),
        _ => false,
    }
}

fn has_word(s: &str, word: &str) -> bool {
    let bytes = s.as_bytes();
    let mut from = 0;
    while let Some(i) = s[from..].find(word) {
        let at = from + i;
        let before = at == 0 || !is_ident(bytes[at - 1] as char);
        let after = at + word.len() >= s.len() || !is_ident(bytes[at + word.len()] as char);
        if before && after {
            return true;
        }
        from = at + word.len();
    }
    false
}

fn replace_word(s: &str, from_word: &str, to_word: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut pos = 0;
    while let Some(i) = s[pos..].find(from_word) {
        let at = pos + i;
        let before = at == 0 || !is_ident(bytes[at - 1] as char);
        let after = at + from_word.len() >= s.len() || !is_ident(bytes[at + from_word.len()] as char);
        out.push_str(&s[pos..at]);
        if before && after {
            out.push_str(to_word);
        } else {
            out.push_str(from_word);
        }
        pos = at + from_word.len();
    }
    out.push_str(&s[pos..]);
    out
}

fn fresh_temp(source: &str) -> String {
    for candidate in ["tmp", "swap_tmp", "swap_t"] {
        if !has_word(source, candidate) {
            return candidate.to_string();
        }
    }
    for i in 0..100 {
        let candidate = format!("swap_tmp_{i}");
        if !has_word(source, &candidate) {
            return candidate;
        }
    }
    "swap_tmp_x".to_string()
}

/// Find the line range `(open_brace_line, close_brace_line)` of function `name`.
fn function_span(lines: &[String], name: &str) -> Option<(usize, usize)> {
    let mut sig_line = None;
    for (i, line) in lines.iter().enumerate() {
        if line.starts_with(' ') || line.starts_with('\t') || line.starts_with('#') {
            continue;
        }
        if has_word(line, name) && line.contains('(') && !line.trim_end().ends_with(';') {
            sig_line = Some(i);
            break;
        }
    }
    let start = sig_line?;
    let mut open_line = None;
    for (i, line) in lines.iter().enumerate().skip(start) {
        if line.contains('{') {
            open_line = Some(i);
            break;
        }
        if line.trim_end().ends_with(';') {
            return None;
        }
    }
    let open = open_line?;
    let mut depth = 0i32;
    for (i, line) in lines.iter().enumerate().skip(open) {
        for c in line.chars() {
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
                if depth == 0 {
                    return Some((open, i));
                }
            }
        }
    }
    None
}

/// Parse a simple local declaration `TYPE NAME;` -> `(type_str, var_name, indent)`.
fn parse_simple_decl(line: &str) -> Option<(String, String, String)> {
    let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
    let trimmed = line.trim();
    let body = trimmed.strip_suffix(';')?.trim();
    if body.contains('=') || body.contains('(') || body.contains(',') || body.contains('[') {
        return None;
    }
    let split_at = body.rfind(|c: char| c.is_whitespace() || c == '*')?;
    let (ty_part, name_part) = if body.as_bytes()[split_at] == b'*' {
        (&body[..=split_at], &body[split_at + 1..])
    } else {
        (&body[..split_at], &body[split_at + 1..])
    };
    let ty = ty_part.trim();
    let name = name_part.trim();
    if ty.is_empty() || !is_plain_ident(name) {
        return None;
    }
    let first_word = ty.split_whitespace().next()?;
    if matches!(first_word, "return" | "goto" | "break" | "continue" | "else" | "case") {
        return None;
    }
    Some((ty.to_string(), name.to_string(), indent))
}

/// Parse `LHS = RHS;` where LHS is a plain identifier -> `(indent, lhs, rhs)`.
fn parse_assign(line: &str) -> Option<(String, String, String)> {
    let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
    let trimmed = line.trim();
    let body = trimmed.strip_suffix(';')?.trim();
    let eq = body.find('=')?;
    if eq == 0 || body[eq + 1..].starts_with('=') {
        return None;
    }
    let lhs = body[..eq].trim();
    if matches!(lhs.chars().last(), Some('+' | '-' | '*' | '/' | '|' | '&' | '^' | '<' | '>' | '!' | '%')) {
        return None;
    }
    if !is_plain_ident(lhs) {
        return None;
    }
    let rhs = body[eq + 1..].trim();
    if rhs.is_empty() {
        return None;
    }
    Some((indent, lhs.to_string(), rhs.to_string()))
}

/// Strip matching outer parentheses from `s`.
fn strip_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0i32;
        let mut wraps = true;
        for (i, c) in t.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i + 1 < t.len() {
                        wraps = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps && depth == 0 {
            s = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

/// Strip outer `(0, ...)` comma wrapper if present.
fn strip_zero_comma(s: &str) -> &str {
    let inner = strip_parens(s);
    if let Some(rest) = inner.strip_prefix("0,") {
        strip_parens(rest)
    } else if let Some(rest) = inner.strip_prefix("0 ,") {
        strip_parens(rest)
    } else {
        inner
    }
}

/// Find top-level binary operator `op` (outside parentheses) in `s`.
fn split_top_level(s: &str, op: char) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ch if ch == op && depth == 0 => {
                return Some((s[..i].trim(), s[i + 1..].trim()));
            }
            _ => {}
        }
    }
    None
}

fn is_one_literal(s: &str) -> bool {
    let t = strip_zero_comma(s);
    matches!(t, "1" | "1.0" | "1.0f" | "1.0F" | "1f" | "1F")
}

fn is_zero_literal(s: &str) -> bool {
    let t = strip_zero_comma(s);
    matches!(t, "0" | "0.0" | "0.0f" | "0.0F")
}

/// If `rhs` is an identity wrapper around a single plain identifier `A`
/// (e.g. `A`, `(0, A)`, `((0, A)) * ((0, 1.0f))`, `A * 1.0f`, `A + 0.0f`), return `Some(A)`.
fn identity_source_ident(rhs: &str) -> Option<String> {
    let t = strip_zero_comma(rhs);
    if is_plain_ident(t) {
        return Some(t.to_string());
    }
    if let Some((l, r)) = split_top_level(t, '*') {
        if is_one_literal(r) {
            return identity_source_ident(l);
        }
        if is_one_literal(l) {
            return identity_source_ident(r);
        }
    }
    if let Some((l, r)) = split_top_level(t, '+') {
        if is_zero_literal(r) {
            return identity_source_ident(l);
        }
        if is_zero_literal(l) {
            return identity_source_ident(r);
        }
    }
    None
}

struct SwapSite {
    l1: usize,
    l2: usize,
    l3: usize,
    temp: String,
    x: String,
    y: String,
    indent1: String,
    indent3: String,
}

fn find_swaps(lines: &[String], start: usize, end: usize, decls: &BTreeMap<String, String>) -> Vec<SwapSite> {
    let mut out = vec![];
    let non_empty: Vec<usize> = (start..end).filter(|&i| !lines[i].trim().is_empty()).collect();
    for w in non_empty.windows(3) {
        let (l1, l2, l3) = (w[0], w[1], w[2]);
        let (Some((i1, a1, x1)), Some((_, x2, y2)), Some((i3, y3, a3))) =
            (parse_assign(&lines[l1]), parse_assign(&lines[l2]), parse_assign(&lines[l3]))
        else {
            continue;
        };
        if a1 == a3 && x1 == x2 && y2 == y3 && a1 != x1 && a1 != y2 && x1 != y2 && decls.contains_key(&a1) {
            out.push(SwapSite {
                l1,
                l2,
                l3,
                temp: a1,
                x: x1,
                y: y2,
                indent1: i1,
                indent3: i3,
            });
        }
    }
    out
}

/// Find the preceding `if (...) { ... } else { ... }` block ending just before `copy_line`.
/// Returns `(if_start_line, else_end_line, lines_assigning_var)` if both branches assign `var`
/// and neither branch nor the condition mentions `other`.
fn preceding_if_else_assigning(
    lines: &[String],
    body_start: usize,
    copy_line: usize,
    var: &str,
    other: &str,
) -> Option<(usize, usize, Vec<usize>)> {
    let mut idx = copy_line;
    while idx > body_start {
        idx -= 1;
        if !lines[idx].trim().is_empty() {
            break;
        }
    }
    if lines[idx].trim() != "}" {
        return None;
    }
    // Walk backwards to find the matching `{` of the else block.
    let else_close = idx;
    let mut depth = 0i32;
    let mut else_open = None;
    for i in (body_start..=else_close).rev() {
        for c in lines[i].chars().rev() {
            if c == '}' {
                depth += 1;
            } else if c == '{' {
                depth -= 1;
                if depth == 0 {
                    else_open = Some(i);
                    break;
                }
            }
        }
        if else_open.is_some() {
            break;
        }
    }
    let else_open = else_open?;
    // Find `else` on `else_open` (handling both `else {` and `} else {`) or the previous non-empty line.
    let is_else_line = |l: &str| {
        let t = l.trim_start();
        t.starts_with("else") || (t.starts_with('}') && t[1..].trim_start().starts_with("else"))
    };
    let else_kw_line = if is_else_line(&lines[else_open]) {
        else_open
    } else {
        let mut p = else_open;
        while p > body_start {
            p -= 1;
            if !lines[p].trim().is_empty() {
                break;
            }
        }
        if !is_else_line(&lines[p]) {
            return None;
        }
        p
    };
    // Find the closing `}` of the `if` block before `else_kw_line`.
    let if_close = if lines[else_kw_line].trim_start().starts_with('}') {
        else_kw_line
    } else {
        let mut p = else_kw_line;
        while p > body_start {
            p -= 1;
            if !lines[p].trim().is_empty() {
                break;
            }
        }
        if lines[p].trim() != "}" {
            return None;
        }
        p
    };
    // Walk backwards to find the matching `{` of the `if` block.
    depth = 0;
    let mut if_open = None;
    for i in (body_start..=if_close).rev() {
        let slice = if i == if_close && i == else_kw_line {
            let else_pos = lines[i].find("else").unwrap_or(lines[i].len());
            &lines[i][..else_pos]
        } else {
            &lines[i]
        };
        for c in slice.chars().rev() {
            if c == '}' {
                depth += 1;
            } else if c == '{' {
                depth -= 1;
                if depth == 0 {
                    if_open = Some(i);
                    break;
                }
            }
        }
        if if_open.is_some() {
            break;
        }
    }
    let if_open = if_open?;
    let if_head = if lines[if_open].trim_start().starts_with("if") {
        if_open
    } else {
        let mut p = if_open;
        while p > body_start {
            p -= 1;
            if !lines[p].trim().is_empty() {
                break;
            }
        }
        if !lines[p].trim_start().starts_with("if") {
            return None;
        }
        p
    };

    // Check safety: `other` must not appear anywhere in `if_head..=else_close`,
    // and `var` must not appear on `if_head` or on the RHS of any assignment or non-assign line.
    let mut assign_lines = vec![];
    let mut in_then = false;
    let mut in_else = false;
    for (i, line) in lines.iter().enumerate().take(else_close + 1).skip(if_head) {
        if has_word(line, other) {
            return None;
        }
        if has_word(line, var) {
            let Some((_, lhs, rhs)) = parse_assign(line) else {
                return None;
            };
            if lhs != var || has_word(&rhs, var) {
                return None;
            }
            assign_lines.push(i);
            if i > if_open && i < if_close {
                in_then = true;
            } else if i > else_open && i < else_close {
                in_else = true;
            }
        }
    }
    if in_then && in_else {
        Some((if_head, else_close, assign_lines))
    } else {
        None
    }
}

struct CopyReverse {
    copy_line: usize,
    src_var: String,
    dst_var: String,
    upstream_assign_lines: Vec<usize>,
    copy_indent: String,
    copy_rhs: String,
}

fn find_copy_reverses(
    lines: &[String],
    body_start: usize,
    body_end: usize,
    decls: &BTreeMap<String, String>,
) -> Vec<CopyReverse> {
    let mut out = vec![];
    for line_idx in body_start..body_end {
        let Some((indent, dst, rhs)) = parse_assign(&lines[line_idx]) else {
            continue;
        };
        let Some(src) = identity_source_ident(&rhs) else {
            continue;
        };
        if src == dst {
            continue;
        }
        let (Some(src_ty), Some(dst_ty)) = (decls.get(&src), decls.get(&dst)) else {
            continue;
        };
        if src_ty != dst_ty {
            continue;
        }
        if let Some((_, _, assign_lines)) = preceding_if_else_assigning(lines, body_start, line_idx, &src, &dst) {
            out.push(CopyReverse {
                copy_line: line_idx,
                src_var: src,
                dst_var: dst,
                upstream_assign_lines: assign_lines,
                copy_indent: indent,
                copy_rhs: rhs,
            });
        }
    }
    out
}

fn apply_swap_split(lines: &mut Vec<String>, swap: &SwapSite, tmp_name: &str, decl_insert: usize, decl_line: String) {
    lines[swap.l1] = format!("{}{tmp_name} = {};", swap.indent1, swap.x);
    lines[swap.l3] = format!("{}{} = {tmp_name};", swap.indent3, swap.y);
    lines.insert(decl_insert, decl_line);
}

fn apply_copy_reverse(lines: &mut [String], cr: &CopyReverse) {
    for &al in &cr.upstream_assign_lines {
        if let Some((ind, _, rhs)) = parse_assign(&lines[al]) {
            lines[al] = format!("{ind}{} = {rhs};", cr.dst_var);
        }
    }
    let new_rhs = replace_word(&cr.copy_rhs, &cr.src_var, &cr.dst_var);
    lines[cr.copy_line] = format!("{}{} = {new_rhs};", cr.copy_indent, cr.src_var);
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let fn_name: String = name.iter().collect();
    let had_trailing_nl = src.ends_with('\n');
    let lines: Vec<String> = src.lines().map(|l| l.to_string()).collect();

    let Some((open_line, close_line)) = function_span(&lines, &fn_name) else {
        return vec![];
    };

    // Collect leading local declarations inside the function body.
    let mut decls: BTreeMap<String, String> = BTreeMap::new();
    let mut decl_insert = open_line + 1;
    let mut decl_indent = "  ".to_string();
    let mut i = open_line + 1;
    while i < close_line {
        let t = lines[i].trim();
        if t.is_empty() {
            i += 1;
            continue;
        }
        if let Some((ty, var, ind)) = parse_simple_decl(&lines[i]) {
            decls.insert(var, ty);
            decl_indent = ind;
            decl_insert = i + 1;
            i += 1;
        } else {
            break;
        }
    }
    let body_start = decl_insert;
    if body_start >= close_line {
        return vec![];
    }

    let swaps = find_swaps(&lines, body_start, close_line, &decls);
    let copies = find_copy_reverses(&lines, body_start, close_line, &decls);

    let join_lines = |ls: &[String]| -> String {
        let mut s = ls.join("\n");
        if had_trailing_nl {
            s.push('\n');
        }
        s
    };

    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen = std::collections::BTreeSet::new();
    let mut push_variant = |candidate: String| {
        if candidate != src && seen.insert(candidate.clone()) && out.len() < LIMIT {
            out.push((FAMILY.chars().collect(), candidate.chars().collect()));
        }
    };

    let tmp_name = fresh_temp(&src);

    // 1. Combined: swap temp split + upstream copy direction reversal for the same variable `A`.
    for sw in &swaps {
        let Some(ty) = decls.get(&sw.temp) else { continue };
        for cr in &copies {
            if cr.copy_line < sw.l1 && cr.src_var == sw.temp {
                let mut ls = lines.clone();
                apply_copy_reverse(&mut ls, cr);
                let decl_line = format!("{decl_indent}{ty} {tmp_name};");
                apply_swap_split(&mut ls, sw, &tmp_name, decl_insert, decl_line);
                push_variant(join_lines(&ls));
            }
        }
    }

    // 2. Swap temp split alone when the swap temp is also used outside the swap.
    for sw in &swaps {
        let used_outside = (body_start..close_line)
            .any(|idx| idx != sw.l1 && idx != sw.l2 && idx != sw.l3 && has_word(&lines[idx], &sw.temp));
        if !used_outside {
            continue;
        }
        let Some(ty) = decls.get(&sw.temp) else { continue };
        let mut ls = lines.clone();
        let decl_line = format!("{decl_indent}{ty} {tmp_name};");
        apply_swap_split(&mut ls, sw, &tmp_name, decl_insert, decl_line);
        push_variant(join_lines(&ls));
    }

    // 3. Copy direction reversal alone.
    for cr in &copies {
        let mut ls = lines.clone();
        apply_copy_reverse(&mut ls, cr);
        push_variant(join_lines(&ls));
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "swap_temp_copy_direction.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, name: &str) -> Vec<(String, String)> {
        let sc: Vec<char> = source.chars().collect();
        let nc: Vec<char> = name.chars().collect();
        variants(&sc, &nc)
            .into_iter()
            .map(|(f, c)| (f.into_iter().collect(), c.into_iter().collect()))
            .collect()
    }

    const NEAR_MATCH: &str = "\
f32 func_802D054C(f32 arg0, f32 arg1, f32 arg2)
{
  f32 var_fa0;
  f32 var_fa1;
  f32 var_fv0_3;
  f32 var_fv1;
  var_fv1 = (0, (arg0 > 0.0f) ? ((f32) arg0) : ((f32) (-arg0)));
  var_fa0 = ((arg1 > (((0, (arg0 > 0.0f) ? ((f32) arg0) : ((f32) (-arg0)))) * 0.0f)) ? ((f32) arg1) : ((f32) (-arg1))) * 1.0f;
  if (arg2 > 0.0f)
  {
    f32 var_fv0_3_a1;
    var_fv0_3_a1 = arg2;
    var_fa1 = var_fv0_3_a1;
  }
  else
  {
    f32 var_fv0_3_a2;
    var_fv0_3_a2 = -arg2;
    var_fa1 = var_fv0_3_a2;
  }
  var_fv0_3 = ((0, var_fa1)) * ((0, 1.0f));
  if (var_fv1 < var_fa0)
  {
    var_fa1 = var_fv1;
    var_fv1 = var_fa0;
    var_fa0 = var_fa1;
  }
  if (var_fv1 < var_fv0_3)
  {
    var_fa1 = var_fv1;
    var_fv1 = var_fv0_3;
  }
  return (var_fv1 * 1.0f) + ((var_fa0 + var_fa1) * 0.25f);
}
";

    #[test]
    fn combined_split_and_reverse_emitted_first() {
        let out = run(NEAR_MATCH, "func_802D054C");
        assert!(!out.is_empty());
        assert_eq!(out[0].0, FAMILY);
        let child = &out[0].1;
        assert!(child.contains("  f32 tmp;\n"), "{child}");
        assert!(child.contains("    var_fv0_3 = var_fv0_3_a1;\n"), "{child}");
        assert!(child.contains("    var_fv0_3 = var_fv0_3_a2;\n"), "{child}");
        assert!(child.contains("  var_fa1 = ((0, var_fv0_3)) * ((0, 1.0f));\n"), "{child}");
        assert!(child.contains("    tmp = var_fv1;\n    var_fv1 = var_fa0;\n    var_fa0 = tmp;\n"), "{child}");
    }

    #[test]
    fn plain_copy_and_swap_also_matched() {
        let src = "\
void f(f32 x, f32 y, f32 z) {
    f32 a;
    f32 b;
    if (z > 0.0f) {
        a = z;
    } else {
        a = -z;
    }
    b = a;
    if (x < y) {
        a = x;
        x = y;
        y = a;
    }
}
";
        let out = run(src, "f");
        assert!(out.iter().any(|(_, c)| {
            c.contains("    f32 tmp;\n")
                && c.contains("        b = z;\n")
                && c.contains("        b = -z;\n")
                && c.contains("    a = b;\n")
                && c.contains("        tmp = x;\n        x = y;\n        y = tmp;\n")
        }));
    }

    #[test]
    fn skips_when_swap_temp_is_already_private_and_no_copy() {
        let src = "\
void f(f32 x, f32 y) {
    f32 t;
    if (x < y) {
        t = x;
        x = y;
        y = t;
    }
}
";
        assert!(run(src, "f").is_empty());
    }
}
