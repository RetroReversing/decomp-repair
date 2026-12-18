//! Rust-only repair: fold m2c's comma-assigned boolean temp + `goto` else-label ladder back into a single
//! compound `if (...) { ... } else { ... }` with a materialized `((A && !B) == 0)` short-circuit term.
//!
//! When IDO 5.3 `-O2` compiles:
//! ```c
//! if ((((u32)X) != 0) && !(X & 0x400) && (Q == 0) && ((((X & 0x40) != 0) && !((X & 0x200) != 0)) == 0)) {
//!     THEN;
//! } else {
//!     ELSE;
//! }
//! ```
//! it hoists `(X & 0x40) != 0` (`sltu $t8, $zero, $v1`) above the `Q` branch and materializes `(A && !B)` as a 0/1
//! value before comparing `== 0`. m2c decompiles that hoisted `sltu` and materialized short-circuit as:
//! ```c
//! if (PREFIX && ((t = A, Q))) {
//!     v = t;
//!     if (t != 0) {
//!         s = B; v = s == 0;
//!     }
//!     if (v == 0) {
//!         THEN;
//!     } else {
//!         goto L;
//!     }
//! } else {
//! L:
//!     ELSE;
//! }
//! ```
//! Keeping the `goto L` forces the `else` label's `lui` down into the tail and leaves `v` in `$a0` instead of `$v1`.
//! Folding the ladder back into one compound `if`/`else` restores the hoisted `lui` and exact `sltu`/`sltiu` flow;
//! when `PREFIX` also carries a widening cast (`(unsigned long)` or `(u32)`) on a later bit-test of `X` after `X != 0`,
//! moving the `(u32)` cast to the leading `X != 0` test places IDO's `move $v0, $v1` copy in the second branch's delay
//! slot.
//!
//! Case: `func_802CC65C` (`aero-fighters-assaul`, 151 insns, `ido-5.3 -O2 -mips2 -G 0 -non_shared -Xcpluscomm
//! -Wab,-r4300_mul`): saved best 190 -> 60 (folded) -> 0 (with `(u32)` shifted to the leading `!= 0` test).

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_comma_bool_goto_fold";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 92,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !s.as_bytes()[0].is_ascii_digit()
}

fn close_delim(s: &str, open: usize, left: u8, right: u8) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0i32;
    for (i, &c) in b.iter().enumerate().skip(open) {
        if c == left {
            depth += 1;
        } else if c == right {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if t.starts_with('(') && t.ends_with(')') && close_delim(t, 0, b'(', b')') == Some(t.len()) {
            s = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

/// Split `cond` at the last top-level `&&` into `(prefix, tail)`.
fn split_last_and(cond: &str) -> Option<(&str, &str)> {
    let s = strip_outer_parens(cond);
    let b = s.as_bytes();
    let mut depth = 0i32;
    let mut last = None;
    let mut i = 0;
    while i + 1 < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'&' if depth == 0 && b[i + 1] == b'&' => {
                last = Some(i);
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    let pos = last?;
    Some((s[..pos].trim(), s[pos + 2..].trim()))
}

/// Parse `(T = A, Q)` (with any outer parens) into `(T, A, Q)`.
fn parse_comma_assign(tail: &str) -> Option<(&str, &str, &str)> {
    let s = strip_outer_parens(tail);
    let b = s.as_bytes();
    let mut depth = 0i32;
    let mut comma = None;
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                comma = Some(i);
                break;
            }
            _ => {}
        }
    }
    let comma = comma?;
    let lhs = s[..comma].trim();
    let q = s[comma + 1..].trim();
    let (var, expr) = lhs.split_once('=')?;
    let var = var.trim();
    let expr = expr.trim();
    if expr.starts_with('=') || !is_ident(var) || expr.is_empty() || q.is_empty() {
        return None;
    }
    Some((var, expr, q))
}

/// Parse `if (COND) { BODY }` starting at `start` (ignoring leading whitespace).
/// Returns `(cond, body_inner, after_close_brace)`.
fn parse_if_block(s: &str, start: usize) -> Option<(&str, &str, usize)> {
    let rest = &s[start..];
    let ws = rest.len() - rest.trim_start().len();
    let base = start + ws;
    let r = &s[base..];
    if !r.starts_with("if") {
        return None;
    }
    let after_if = &r[2..];
    if after_if.as_bytes().first().is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_') {
        return None;
    }
    let open_p = base + 2 + (after_if.len() - after_if.trim_start().len());
    if s.as_bytes().get(open_p) != Some(&b'(') {
        return None;
    }
    let close_p = close_delim(s, open_p, b'(', b')')?;
    let cond = s[open_p + 1..close_p - 1].trim();
    let after_p = &s[close_p..];
    let open_b = close_p + (after_p.len() - after_p.trim_start().len());
    if s.as_bytes().get(open_b) != Some(&b'{') {
        return None;
    }
    let close_b = close_delim(s, open_b, b'{', b'}')?;
    let body = &s[open_b + 1..close_b - 1];
    Some((cond, body, close_b))
}

/// Parse `else { BODY }` starting at `start` (ignoring leading whitespace).
fn parse_else_block(s: &str, start: usize) -> Option<(&str, usize)> {
    let rest = &s[start..];
    let ws = rest.len() - rest.trim_start().len();
    let base = start + ws;
    let r = &s[base..];
    if !r.starts_with("else") {
        return None;
    }
    let after_else = &r[4..];
    if after_else.as_bytes().first().is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_') {
        return None;
    }
    let open_b = base + 4 + (after_else.len() - after_else.trim_start().len());
    if s.as_bytes().get(open_b) != Some(&b'{') {
        return None;
    }
    let close_b = close_delim(s, open_b, b'{', b'}')?;
    Some((&s[open_b + 1..close_b - 1], close_b))
}

/// Parse the inner negation body of `if (T != 0) { ... }`:
/// supports `S = B; V = S == 0;`, `S = B; V = (S == 0);`, `V = (B) == 0;`, or `V = !(B);`.
fn parse_negated_assign<'a>(inner: &'a str, v: &str) -> Option<&'a str> {
    let stmts: Vec<&str> = inner.split(';').map(|x| x.trim()).filter(|x| !x.is_empty()).collect();
    if stmts.len() == 2 {
        let (s_var, b_expr) = stmts[0].split_once('=')?;
        let s_var = s_var.trim();
        let b_expr = b_expr.trim();
        if !is_ident(s_var) || b_expr.starts_with('=') {
            return None;
        }
        let (v_lhs, v_rhs) = stmts[1].split_once('=')?;
        if v_lhs.trim() != v || v_rhs.trim().starts_with('=') {
            return None;
        }
        let rhs = strip_outer_parens(v_rhs.trim());
        if rhs == format!("{s_var} == 0") || rhs == format!("!{s_var}") || rhs == format!("!({s_var})") {
            return Some(b_expr);
        }
        return None;
    }
    if stmts.len() == 1 {
        let (v_lhs, v_rhs) = stmts[0].split_once('=')?;
        if v_lhs.trim() != v || v_rhs.trim().starts_with('=') {
            return None;
        }
        let rhs = strip_outer_parens(v_rhs.trim());
        if let Some(b) = rhs.strip_suffix("== 0") {
            return Some(strip_outer_parens(b.trim()));
        }
        if let Some(b) = rhs.strip_prefix('!') {
            return Some(strip_outer_parens(b.trim()));
        }
    }
    None
}

/// If `prefix` has `X != 0` and a later `((unsigned long) X)` or `((u32) X)` cast,
/// shift the `(u32)` cast to `((u32)X) != 0` and drop the cast on the later occurrence.
fn shift_u32_cast_to_leading_nonzero(prefix: &str) -> Option<String> {
    for cast in ["(unsigned long)", "(u32)"] {
        let Some(pos) = prefix.find(cast) else { continue };
        let after = prefix[pos + cast.len()..].trim_start();
        let ident_len = after.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
        if ident_len == 0 {
            continue;
        }
        let sym = &after[..ident_len];
        if !is_ident(sym) {
            continue;
        }
        let nonzero = format!("{sym} != 0");
        let Some(nz_pos) = prefix.find(&nonzero) else { continue };
        if nz_pos >= pos {
            continue;
        }
        // Remove `cast` (and optional wrapping parens around `(cast sym)`) at `pos`.
        let cast_end = pos + cast.len() + (prefix[pos + cast.len()..].len() - after.len()) + ident_len;
        let (rm_start, rm_end) = if pos > 0
            && prefix.as_bytes()[pos - 1] == b'('
            && prefix.as_bytes().get(cast_end) == Some(&b')')
        {
            (pos - 1, cast_end + 1)
        } else {
            (pos, cast_end)
        };
        let without_later = format!("{}{}{}", &prefix[..rm_start], sym, &prefix[rm_end..]);
        let shifted = without_later.replacen(&nonzero, &format!("((u32){sym}) != 0"), 1);
        if shifted != prefix {
            return Some(shifted);
        }
    }
    None
}

fn word_count(s: &str, w: &str) -> usize {
    let b = s.as_bytes();
    let is_w = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    s.match_indices(w)
        .filter(|&(k, _)| (k == 0 || !is_w(b[k - 1])) && (k + w.len() >= b.len() || !is_w(b[k + w.len()])))
        .count()
}

/// Drop simple `T var;` declaration lines when `var` is no longer referenced elsewhere in `body`.
fn drop_unused_decl(body: &str, var: &str) -> String {
    if word_count(body, var) != 1 {
        return body.to_string();
    }
    let mut out = Vec::new();
    for line in body.split('\n') {
        let t = line.trim();
        if t.ends_with(&format!(" {var};")) && !t.contains('=') && !t.contains('(') {
            continue;
        }
        out.push(line);
    }
    out.join("\n")
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let mut output = Vec::new();
    let mut search_from = 0;

    while let Some(rel) = original[search_from..].find("if") {
        let if_pos = search_from + rel;
        search_from = if_pos + 2;
        if if_pos > 0 {
            let prev = original.as_bytes()[if_pos - 1];
            if prev.is_ascii_alphanumeric() || prev == b'_' {
                continue;
            }
        }
        let Some((outer_cond, outer_then, after_then)) = parse_if_block(&original, if_pos) else {
            continue;
        };
        let Some((outer_else, after_else)) = parse_else_block(&original, after_then) else {
            continue;
        };
        let Some((prefix, tail)) = split_last_and(outer_cond) else {
            continue;
        };
        let Some((t_var, a_expr, q_expr)) = parse_comma_assign(tail) else {
            continue;
        };

        // Parse outer_then: `V = T; if (T != 0) { ... } if (V == 0) { THEN } else { goto L; }`
        let Some(semi1) = outer_then.find(';') else { continue };
        let assign1 = outer_then[..semi1].trim();
        let Some((v_var, v_rhs)) = assign1.split_once('=') else { continue };
        let v_var = v_var.trim();
        if v_rhs.trim() != t_var || !is_ident(v_var) {
            continue;
        }

        let Some((c1, inner1, after_c1)) = parse_if_block(outer_then, semi1 + 1) else {
            continue;
        };
        let c1_clean = strip_outer_parens(c1);
        if c1_clean != format!("{t_var} != 0") && c1_clean != t_var {
            continue;
        }
        let Some(b_expr) = parse_negated_assign(inner1, v_var) else {
            continue;
        };

        let Some((c2, then_body, after_c2)) = parse_if_block(outer_then, after_c1) else {
            continue;
        };
        let c2_clean = strip_outer_parens(c2);
        if c2_clean != format!("{v_var} == 0") && c2_clean != format!("!{v_var}") {
            continue;
        }
        let Some((goto_else, after_goto_else)) = parse_else_block(outer_then, after_c2) else {
            continue;
        };
        if !outer_then[after_goto_else..].trim().is_empty() {
            continue;
        }
        let goto_stmt = goto_else.trim();
        let Some(label) = goto_stmt.strip_prefix("goto ").and_then(|s| s.strip_suffix(';')).map(|s| s.trim()) else {
            continue;
        };
        if !is_ident(label) {
            continue;
        }

        // outer_else must start with `LABEL:`
        let else_trimmed = outer_else.trim_start();
        let label_colon = format!("{label}:");
        let Some(else_rest) = else_trimmed.strip_prefix(&label_colon) else {
            continue;
        };
        // Only remove the label if nothing else jumps to it.
        if word_count(&original[..if_pos], label) != 0 || word_count(&original[after_else..], label) != 0 {
            continue;
        }

        let line_start = original[..if_pos].rfind('\n').map_or(0, |k| k + 1);
        let indent = &original[line_start..if_pos];

        let mut cond_variants = vec![format!(
            "({prefix}) && ({q_expr}) && ((({a_expr}) && !({b_expr})) == 0)"
        )];
        if let Some(shifted_prefix) = shift_u32_cast_to_leading_nonzero(prefix) {
            cond_variants.push(format!(
                "({shifted_prefix}) && ({q_expr}) && ((({a_expr}) && !({b_expr})) == 0)"
            ));
        }

        for cond in cond_variants {
            let replacement = format!(
                "if ({cond})\n{indent}{{{then_body}}}\n{indent}else\n{indent}{{{else_rest}}}"
            );
            let mut new_body = format!("{}{}{}", &original[..if_pos], replacement, &original[after_else..]);
            new_body = drop_unused_decl(&new_body, t_var);
            new_body = drop_unused_decl(&new_body, v_var);
            let mut child: Vec<char> = source[..part.opening + 1].to_vec();
            child.extend(new_body.chars());
            child.extend(source[part.end - 1..].iter());
            output.push((cs(FAMILY), child));
        }
    }

    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_comma_bool_goto_fold.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"u8 func_802CC65C(void *arg0)
{
  u8 sp1F;
  s32 sp18;
  s32 temp_t8_2;
  s32 var_v1;
  switch (*((u8 *) (((char *) arg0) + 0x1B)))
  {
    case 5:
      if (((D_80348BA2 != 0) && (!(((unsigned long) D_80348BA2) & 0x400))) && ((temp_t8_2 = (D_80348BA2 & 0x40) != 0, D_8032AA90 == 0)))
    {
      var_v1 = temp_t8_2;
      if (temp_t8_2 != 0)
      {
        sp18 = (D_80348BA2 & 0x200) != 0; var_v1 = sp18 == 0;
      }
      if (var_v1 == 0)
      {
        D_8032AA80 = func_8030A2A8();
        sp1F = 0;
      }
      else
      {
        goto block_27;
      }
    }
    else
    {
      block_27:
      func_80231A24(D_803276E0);
    }
      break;
  }
  return sp1F;
}
"#;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_802CC65C")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn folds_comma_bool_goto_ladder_and_shifts_cast() {
        let t = texts(SOURCE);
        assert_eq!(t.len(), 2, "expected 2 variants, got {}", t.len());
        assert!(!t[0].contains("goto block_27"));
        assert!(!t[0].contains("temp_t8_2"));
        assert!(!t[0].contains("var_v1"));
        assert!(t[0].contains("(((D_80348BA2 & 0x40) != 0) && !((D_80348BA2 & 0x200) != 0)) == 0"));
        assert!(t[1].contains("(((u32)D_80348BA2) != 0) && (!(D_80348BA2 & 0x400))"));
        assert!(!t[1].contains("unsigned long"));
    }

    #[test]
    fn declines_when_label_is_used_elsewhere() {
        let with_other_goto = SOURCE.replace("break;", "goto block_27;\n      break;");
        assert!(texts(&with_other_goto).is_empty());
    }
}
