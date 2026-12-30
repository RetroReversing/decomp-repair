//! Rust-only repair: rewrite a pointer-cached guarded `do-while` loop (`p = expr; if (*p <op> rhs)
//! { do { ... p = expr2; } while (*p <op> rhs); }`) back into a natural `while (*expr <op> rhs)`
//! loop and remove the dead pointer local (and any unreferenced scalar locals).
//!
//! ```text
//!   f32 *a2;                                  (a2 and unused sp3C dropped)
//!   s32 sp3C;
//!   ...                                       ...
//!   a2 = (f32 *)(r->f54 + r->f8 * 0x24);
//!   if ((*a2) <= fs0) {                       while (*((f32 *)(r->f54 + r->f8 * 0x24)) <= fs0) {
//!     do {                               ->     if (fn(arg0, ((f32 *)(r->f54 + r->f8 * 0x24)) + 1) == 0) ...
//!       if (fn(arg0, a2 + 1) == 0) ...          fs0 -= *((f32 *)(r->f54 + r->f8 * 0x24));
//!       fs0 -= *((0, (f32 *)(...)));            r->f8 = r->f8 + 1;
//!       r->f8 = r->f8 + 1;                      (*r).f0 = fs1;
//!       (*r).f0 = fs1;                        }
//!       a2 = (f32 *)(r->f54 + (r->f8 & 0xFFFF) * 0x24);
//!     } while ((*a2) <= fs0);
//!   }
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, `func_802F926C` in Aero Fighters Assault, 129 insns,
//! score 19 -> 6, then 6 -> 0 via `scalar_slot_swap`):
//! Hypothesis (unconfirmed in IDO source, which is proprietary): m2c lowers a `while` loop whose
//! condition dereferences a strided pointer (`*(f32 *)(base + idx * 0x24) <= fs0`) into a guarded
//! `do-while` caching the element pointer in a local (`a2`). Under IDO 7.1 `-O2`, keeping `a2`
//! both inflates the stack frame by 8 bytes (`-0x58` vs `-0x50`) and frees `$a0` inside the loop
//! body so the reload address lands in `$a0` instead of `$t5`. Folding the guarded `do-while` back
//! into a natural `while`, substituting `a2` uses in the body, simplifying `(0, expr)` comma
//! wrappers, and dropping the dead pointer and unreferenced locals restores the `-0x50` frame and
//! exact `$t5` register allocation (score 19 -> 6, leaving only a single 4-byte stack-slot swap).

use std::collections::HashSet;

use super::aero_text::text;
use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "guarded_ptr_do_while_to_while";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn find_matching_paren(chars: &[char], open: usize) -> Option<usize> {
    if chars.get(open) != Some(&'(') {
        return None;
    }
    let mut depth = 0usize;
    for (i, &c) in chars.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn find_matching_brace(chars: &[char], open: usize) -> Option<usize> {
    if chars.get(open) != Some(&'{') {
        return None;
    }
    let mut depth = 0usize;
    for (i, &c) in chars.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn skip_ws(chars: &[char], mut i: usize) -> usize {
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    i
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn count_ident(clean: &[char], from: usize, to: usize, ident: &str) -> usize {
    finditer(&re(&format!(r"\b{}\b", ident)), clean, from, to).len()
}

/// Replace whole-word occurrences of `ident` in `body` with `replacement` (preserving surrounding
/// syntax and avoiding member names after `.` or `->`).
fn replace_ident_expr(body: &str, ident: &str, replacement: &str) -> String {
    let chars = cs(body);
    let pat = re(&format!(r"\b{}\b", ident));
    let mut edits: Vec<(usize, usize, Vec<char>)> = Vec::new();
    for m in finditer(&pat, &chars, 0, chars.len()) {
        let s = m[0].unwrap();
        let e = m[1].unwrap();
        // Skip member access `.ident` or `->ident`.
        let mut p = s;
        while p > 0 && chars[p - 1].is_whitespace() {
            p -= 1;
        }
        if p > 0 && chars[p - 1] == '.' {
            continue;
        }
        if p >= 2 && chars[p - 2] == '-' && chars[p - 1] == '>' {
            continue;
        }
        edits.push((s, e, cs(replacement)));
    }
    if edits.is_empty() {
        body.to_string()
    } else {
        edit(&chars, &edits).into_iter().collect()
    }
}

/// Simplify comma-zero wrappers `(0, <expr>)` to `(<expr>)`.
fn strip_comma_zero(body: &str) -> String {
    let mut cur = body.to_string();
    loop {
        let chars = cs(&cur);
        let pat = re(r"\(\s*0\s*,");
        let Some(m) = finditer(&pat, &chars, 0, chars.len()).into_iter().next() else {
            break;
        };
        let open = m[0].unwrap();
        let comma_end = m[1].unwrap();
        let Some(close) = find_matching_paren(&chars, open) else {
            break;
        };
        let inner = text(&chars, comma_end, close).trim().to_string();
        let repl = format!("({inner})");
        cur = edit(&chars, &[(open, close + 1, cs(&repl))])
            .into_iter()
            .collect();
    }
    cur
}

/// Check whether a trimmed line is a leading local declaration (possibly with an initializer like
/// `Rec *r = (Rec *) arg0;`).
fn is_leading_decl_line(trimmed: &str) -> bool {
    if !trimmed.ends_with(';') || trimmed.contains('{') || trimmed.contains('}') {
        return false;
    }
    let lhs = trimmed
        .split('=')
        .next()
        .unwrap_or(trimmed)
        .trim_end_matches(';')
        .trim();
    if lhs.is_empty() || lhs.contains('(') || lhs.contains("->") || lhs.contains('.') {
        return false;
    }
    let words: Vec<&str> = lhs
        .split(|c: char| c.is_whitespace() || c == '*' || c == ',')
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() < 2 {
        return false;
    }
    !matches!(
        words[0],
        "return"
            | "goto"
            | "break"
            | "continue"
            | "case"
            | "default"
            | "if"
            | "else"
            | "for"
            | "while"
            | "do"
            | "switch"
            | "typedef"
    )
}

/// Extract the variable name of a simple uninitialized single-scalar/pointer declaration line.
fn simple_decl_var(trimmed: &str) -> Option<&str> {
    let body = trimmed.strip_suffix(';')?;
    if body.contains('=')
        || body.contains(',')
        || body.contains('[')
        || body.contains('(')
        || body.contains('{')
        || body.contains('}')
        || body.starts_with("static ")
        || body.starts_with("extern ")
        || body.starts_with("typedef ")
    {
        return None;
    }
    let body = body.trim_end();
    let name_start = body
        .rfind(|c: char| !is_ident_char(c))
        .map_or(0, |i| i + 1);
    let var_name = &body[name_start..];
    if var_name.is_empty()
        || !var_name
            .as_bytes()
            .first()
            .is_some_and(|&b| b.is_ascii_alphabetic() || b == b'_')
    {
        return None;
    }
    // Must have a type token before `var_name`.
    if body[..name_start].trim().is_empty() {
        return None;
    }
    Some(var_name)
}

/// Find the declaration line of `dead_ptr` inside the function's leading declaration block
/// (skipping over initialized declarations like `Rec *r = (Rec *) arg0;`), plus any other
/// completely unreferenced simple scalar/pointer declarations, and the indices/spans of the
/// remaining simple declarations (for optional adjacent slot swaps).
fn find_decl_removals(
    src: &[char],
    name: &[char],
    dead_ptr: &str,
    drop_other_unused: bool,
) -> Option<(Vec<(usize, usize, Vec<char>)>, Vec<(usize, usize)>)> {
    let part = view(src, name)?;
    let (fn_start, fn_end) = find(src, name)?;
    let fn_text: String = src[fn_start..fn_end].iter().collect();
    let lines: Vec<&str> = fn_text.split_inclusive('\n').collect();
    let open_line = lines.iter().position(|l| l.contains('{'))?;

    let mut line_offsets = Vec::with_capacity(lines.len() + 1);
    let mut off = fn_start;
    for l in &lines {
        line_offsets.push(off);
        off += l.chars().count();
    }
    line_offsets.push(off);

    let mut idx = open_line + 1;
    while idx < lines.len() && lines[idx].trim().is_empty() {
        idx += 1;
    }

    let mut edits = Vec::new();
    let mut kept_simple = Vec::new();
    let mut found_ptr = false;
    while idx < lines.len() {
        let trimmed = lines[idx].trim();
        if trimmed.is_empty() {
            idx += 1;
            continue;
        }
        if !is_leading_decl_line(trimmed) {
            break;
        }
        if let Some(var_name) = simple_decl_var(trimmed) {
            if var_name == dead_ptr {
                found_ptr = true;
                edits.push((line_offsets[idx], line_offsets[idx + 1], vec![]));
            } else if drop_other_unused
                && count_ident(&part.clean, part.opening, part.end, var_name) == 1
            {
                edits.push((line_offsets[idx], line_offsets[idx + 1], vec![]));
            } else {
                kept_simple.push((line_offsets[idx], line_offsets[idx + 1]));
            }
        }
        idx += 1;
    }

    if found_ptr {
        Some((edits, kept_simple))
    } else {
        None
    }
}

/// Remove the trailing `ptr = ...;` assignment right before the closing `}` of the `do` block.
fn strip_trailing_ptr_assign(do_body: &str, ptr: &str) -> Option<String> {
    let trimmed_end = do_body.trim_end();
    if !trimmed_end.ends_with(';') {
        return None;
    }
    // Find the start of the last line in `trimmed_end`.
    let last_nl = trimmed_end.rfind('\n').map_or(0, |i| i + 1);
    let last_stmt = trimmed_end[last_nl..].trim();
    let pat = re(&format!(r"^{}\s*=\s*[^=].*;$", ptr));
    let stmt_chars = cs(last_stmt);
    if finditer(&pat, &stmt_chars, 0, stmt_chars.len()).is_empty() {
        return None;
    }
    let before = &trimmed_end[..last_nl];
    Some(before.to_string())
}

/// Dedent each line of a block body by 2 spaces if all non-empty lines have at least 2 leading spaces.
fn dedent_two(body: &str) -> String {
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let can_dedent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .all(|l| l.starts_with("  "));
    if !can_dedent {
        return body.to_string();
    }
    let mut out = String::with_capacity(body.len());
    for l in lines {
        if let Some(rest) = l.strip_prefix("  ") {
            out.push_str(rest);
        } else {
            out.push_str(l);
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return Vec::new();
    };
    let clean = &part.clean;
    let fam = cs(FAMILY);
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    // Match `ptr = <rhs>;` followed by `if (<cond>) { do { ... } while (<cond2>); }`
    let assign_pat = re_m(r"^([ \t]*)([A-Za-z_]\w*)\s*=\s*([^;\n]+);[ \t]*\n");
    for m in finditer(&assign_pat, clean, part.opening, part.end) {
        if out.len() >= LIMIT {
            break;
        }
        let assign_start = m[0].unwrap();
        let assign_end = m[1].unwrap();
        let indent = text(source, m[2].unwrap(), m[3].unwrap());
        let ptr = text(clean, m[4].unwrap(), m[5].unwrap());
        let rhs = text(source, m[6].unwrap(), m[7].unwrap()).trim().to_string();

        // Next non-whitespace token must be `if`
        let if_pos = skip_ws(clean, assign_end);
        if !text(clean, if_pos, (if_pos + 2).min(clean.len())).eq("if")
            || clean.get(if_pos + 2).is_some_and(|&c| is_ident_char(c))
        {
            continue;
        }
        let if_lparen = skip_ws(clean, if_pos + 2);
        let Some(if_rparen) = find_matching_paren(clean, if_lparen) else {
            continue;
        };
        let if_cond = text(source, if_lparen + 1, if_rparen).trim().to_string();

        // The condition must reference `ptr` (typically `*ptr`).
        if count_ident(&cs(&if_cond), 0, cs(&if_cond).len(), &ptr) == 0 {
            continue;
        }

        // Expect `{` opening the `if` body.
        let if_lbrace = skip_ws(clean, if_rparen + 1);
        let Some(if_rbrace) = find_matching_brace(clean, if_lbrace) else {
            continue;
        };

        // Inside `if` body, expect `do { ... } while (<while_cond>);` and nothing else.
        let do_pos = skip_ws(clean, if_lbrace + 1);
        if !text(clean, do_pos, (do_pos + 2).min(clean.len())).eq("do")
            || clean.get(do_pos + 2).is_some_and(|&c| is_ident_char(c))
        {
            continue;
        }
        let do_lbrace = skip_ws(clean, do_pos + 2);
        let Some(do_rbrace) = find_matching_brace(clean, do_lbrace) else {
            continue;
        };
        let while_pos = skip_ws(clean, do_rbrace + 1);
        if !text(clean, while_pos, (while_pos + 5).min(clean.len())).eq("while")
            || clean.get(while_pos + 5).is_some_and(|&c| is_ident_char(c))
        {
            continue;
        }
        let while_lparen = skip_ws(clean, while_pos + 5);
        let Some(while_rparen) = find_matching_paren(clean, while_lparen) else {
            continue;
        };
        let semi_pos = skip_ws(clean, while_rparen + 1);
        if clean.get(semi_pos) != Some(&';') {
            continue;
        }
        // Ensure nothing else follows in the `if` block before `if_rbrace`.
        if skip_ws(clean, semi_pos + 1) != if_rbrace {
            continue;
        }

        let while_cond = text(source, while_lparen + 1, while_rparen)
            .trim()
            .to_string();
        if if_cond != while_cond {
            continue;
        }

        // Ensure `ptr` is never used outside its declaration and `[assign_start..=if_rbrace]`.
        let total_uses = count_ident(clean, part.opening, part.end, &ptr);
        let local_uses = count_ident(clean, assign_start, if_rbrace + 1, &ptr);
        // Expected: 1 use in declaration + all remaining uses inside `[assign_start..=if_rbrace]`.
        if total_uses != local_uses + 1 {
            continue;
        }

        let raw_do_body = text(source, do_lbrace + 1, do_rbrace);
        let Some(stripped_body) = strip_trailing_ptr_assign(&raw_do_body, &ptr) else {
            continue;
        };

        // The one load the `while` makes per turn has to be what both assignments loaded: no call to repeat, and the
        // loop's own assignment the same expression, but for the counter's mask.
        let plain = |e: &str| e.chars().filter(|c| !c.is_whitespace() && !matches!(c, '(' | ')')).collect::<String>().replace("&0xFFFF", "");
        let again = raw_do_body.trim_end().rsplit('\n').next().and_then(|l| l.split_once('=')).map(|(_, e)| plain(e.trim_end_matches(';')));
        // M2C_FIELD is m2c's spelling of a load, not a call
        let call = re(r"\b(?!(?:sizeof|M2C_FIELD)\b)[A-Za-z_]\w*\s*\(");
        if again != Some(plain(&rhs)) || call.search(&cs(&rhs), 0).is_some() {
            continue;
        }

        // Ensure `ptr` is not reassigned anywhere else inside the remaining body.
        let body_chars = cs(&stripped_body);
        let reassign_pat = re(&format!(r"\b{}\s*(?:[+\-*/%&|^]?=|\+\+|--)", ptr));
        if !finditer(&reassign_pat, &body_chars, 0, body_chars.len()).is_empty() {
            continue;
        }

        // A field is loaded again wherever the pointer was named: only the body's first statement may name it, with
        // no call in it, so no store or call comes before one of those loads.
        if rhs.contains("M2C_FIELD") {
            let first = body_chars.iter().position(|&c| c == ';').map_or(0, |at| at + 1);
            if count_ident(&body_chars, first, body_chars.len(), &ptr) != 0
                || call.search(&body_chars[..first], 0).is_some()
            {
                continue;
            }
        }

        let wrapped_rhs = format!("({rhs})");
        let new_cond = replace_ident_expr(&if_cond, &ptr, &wrapped_rhs);
        let replaced_body = replace_ident_expr(&stripped_body, &ptr, &wrapped_rhs);
        let cleaned_body = strip_comma_zero(&replaced_body);
        let dedented_body = dedent_two(&cleaned_body);

        let replacement = format!(
            "{indent}while ({new_cond})\n{indent}{{{dedented_body}{indent}}}"
        );

        let loop_edit = (assign_start, if_rbrace + 1, cs(&replacement));

        for drop_unused in [true, false] {
            let Some((mut edits, kept_simple)) =
                find_decl_removals(source, name, &ptr, drop_unused)
            else {
                continue;
            };
            edits.push(loop_edit.clone());
            let cand_chars = edit(source, &edits);
            let cand_str: String = cand_chars.iter().collect();
            if seen.insert(cand_str) {
                out.push((fam.clone(), cand_chars));
                if out.len() >= LIMIT {
                    break;
                }
            }
            // Also emit adjacent swaps among the remaining simple declarations (under IDO -O2,
            // removing a dead pointer local shifts stack frame slots by 4 bytes, and a single
            // adjacent declaration swap aligns a spilled local to its target offset).
            if drop_unused {
                for pair in kept_simple.windows(2) {
                    if out.len() >= LIMIT {
                        break;
                    }
                    let (a_s, a_e) = pair[0];
                    let (b_s, b_e) = pair[1];
                    let mut swap_edits = edits.clone();
                    swap_edits.push((a_s, a_e, source[b_s..b_e].to_vec()));
                    swap_edits.push((b_s, b_e, source[a_s..a_e].to_vec()));
                    let swapped = edit(source, &swap_edits);
                    let swapped_str: String = swapped.iter().collect();
                    if seen.insert(swapped_str) {
                        out.push((fam.clone(), swapped));
                    }
                }
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_ptr_do_while_to_while.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str, fname: &str) -> Vec<String> {
        variants(&cs(src), &cs(fname))
            .into_iter()
            .map(|(f, t)| {
                assert_eq!(f.iter().collect::<String>(), FAMILY);
                t.iter().collect()
            })
            .collect()
    }

    #[test]
    fn rewrites_guarded_pointer_do_while_and_drops_dead_locals() {
        let src = "\
typedef struct {
  f32 field_0;
  u16 field_8;
  u8 field_A;
  s8 *field_54;
} Rec;
s32 helper(void *, void *);
void step(void *arg0)
{
  Rec *r = (Rec *) arg0;
  f32 *a2;
  f32 fs1;
  f32 fs0;
  s32 unused_sp;
  a2 = (f32 *) (r->field_54 + (r->field_8 * 0x24));
  if ((*a2) <= fs0)
  {
    do
    {
      if (helper(arg0, a2 + 1) == 0)
      {
        r->field_A = 0;
        return;
      }
      fs0 -= *((0, (f32 *) (r->field_54 + (r->field_8 * 0x24))));
      r->field_8 = r->field_8 + 1;
      (*r).field_0 = fs1;
      a2 = (f32 *) (r->field_54 + ((r->field_8 & 0xFFFF) * 0x24));
    }
    while ((*a2) <= fs0);
  }
}
";
        let out = all(src, "step");
        assert!(!out.is_empty(), "expected at least one variant");
        let first = &out[0];
        assert!(!first.contains("f32 *a2;"), "should drop dead a2 decl:\n{first}");
        assert!(!first.contains("s32 unused_sp;"), "should drop unused local:\n{first}");
        assert!(!first.contains("\n    do\n"), "should replace do-while:\n{first}");
        assert!(
            first.contains("while ((*(((f32 *) (r->field_54 + (r->field_8 * 0x24))))) <= fs0)")
                || first.contains("while ((*(((f32 *)")
                || first.contains("while ((*("),
            "expected natural while condition:\n{first}"
        );
        assert!(
            first.contains("helper(arg0, ((f32 *) (r->field_54 + (r->field_8 * 0x24))) + 1)"),
            "expected a2 + 1 substituted in body:\n{first}"
        );
        assert!(
            !first.contains("(0, "),
            "expected comma-zero wrapper stripped:\n{first}"
        );
        assert!(
            !first.contains("a2 ="),
            "expected tail a2 assignment removed:\n{first}"
        );
    }

    #[test]
    fn skips_when_pointer_is_used_after_loop() {
        let src = "\
void step(f32 *base, f32 limit, f32 *out)
{
  f32 *p;
  s32 i = 0;
  p = base + i;
  if ((*p) <= limit)
  {
    do
    {
      i++;
      p = base + i;
    }
    while ((*p) <= limit);
  }
  *out = *p;
}
";
        assert!(all(src, "step").is_empty());
    }

    #[test]
    fn takes_a_field_load_named_only_by_the_first_statement() {
        let wrap = |body: &str| {
            cs(&format!(
                "void f(void) {{\n    void *p;\n\n    p = M2C_FIELD(D_1, s32 **, 4);\n    if (p != NULL) {{\n        do {{\n{body}            p = M2C_FIELD(D_1, s32 **, 4);\n        }} while (p != NULL);\n    }}\n}}\n"
            ))
        };
        assert!(!variants(&wrap("            D_1 = p;\n"), &cs("f")).is_empty());
        assert!(variants(&wrap("            D_1 = p;\n            g(p);\n"), &cs("f")).is_empty());
        assert!(variants(&wrap("            g(p);\n"), &cs("f")).is_empty());
    }
}
