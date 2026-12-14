//! Rust-only repair: unscale a constant-stride index local (`var = (E) * K;` -> `s32 idx = E;`
//! with `(idx * K)` at each use), restore a missing second `$a1` call argument witnessed by
//! `or $a1, $a0, $zero` / `move $a1, $a0` before `jal callee` in MIPS target assembly, and
//! combine both with `do { ... } while (0)` fence removal.
//!
//! Under IDO 7.1 `-O2`, storing a scaled byte offset `((w * y) + x) * 0x4C` into a reused
//! parameter (`arg0`) or scaled local keeps `$a1` occupied and shifts `tx`/`ty`/`w*y+x` up by
//! one register (`$a2`/`$a3`/`$at` instead of `$a1`/`$a2`/`$a3`), while omitting a varargs
//! debug logger's second argument (`arg0`) drops the prologue `or $a1, $a0, $zero` copy.
//! Earlier search passes often wrap the bounds-check `if` in `do { ... } while (0)` to
//! compensate for the missing argument, creating a local minimum where each of the three fixes
//! alone is neutral or worse:
//! - Measured on `aero-fighters-assaul` `func_80211984` (IDO 7.1 `-O2`, 97 insns):
//!   - saved best (fenced, 1-arg call, reused `arg0 = (E) * 0x4C`): 55
//!   - unfence alone: 290; 2nd arg alone: 55; unscale alone: 325
//!   - unfence + 2nd arg: 55; unscale + 2nd arg: 55; unscale + unfence: 270
//!   - unfence + 2nd arg + unscale together: 0 (exact match).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::scaffold_strip;
use super::{cs, escape, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unscaled_stride_index_vararg",
    families: &["unscaled_stride_index_vararg"],
    needs: &["source", "name", "asm"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "unscaled_stride_index_vararg";
const LIMIT: usize = 8;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn parse_const_stride(s: &str) -> Option<u64> {
    let t = s.trim().trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L');
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u64>().ok()
    }
}

/// First parameter name of the function whose body opens at `opening`.
fn first_param_name(clean: &[char], opening: usize) -> Option<String> {
    let close = clean[..opening].iter().rposition(|&c| c == ')')?;
    let mut depth = 0i32;
    let mut open = None;
    for at in (0..=close).rev() {
        match clean[at] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    open = Some(at);
                    break;
                }
            }
            _ => {}
        }
    }
    let open = open?;
    let inner = &clean[open + 1..close];
    let mut depth = 0i32;
    let mut first_end = inner.len();
    for (i, &c) in inner.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                first_end = i;
                break;
            }
            _ => {}
        }
    }
    let text = st(&inner[..first_end]).trim().to_string();
    if text.is_empty() || text == "void" || text == "..." || text.contains('(') {
        return None;
    }
    let without_dims = text.split('[').next().unwrap_or("").trim_end();
    let name_start = without_dims
        .rfind(|c: char| !ident_char(c))
        .map(|p| p + 1)
        .unwrap_or(0);
    let name = without_dims[name_start..].to_string();
    let ty = without_dims[..name_start].trim();
    if name.is_empty()
        || ty.is_empty()
        || name.chars().next().map_or(true, |c| c.is_ascii_digit())
        || ty.contains("f32")
        || ty.contains("f64")
        || ty.contains("float")
        || ty.contains("double")
    {
        return None;
    }
    Some(name)
}

/// Callees in MIPS target asm that are preceded by a copy from `$a0` into `$a1`
/// (`or $a1, $a0, $zero`, `move $a1, $a0`, `addu $a1, $a0, $zero`) with no intervening
/// write to `$a1` or another `jal`.
fn asm_callees_with_a1_from_a0(asm: &[char]) -> Vec<String> {
    let text = st(asm);
    let mut a1_holds_a0 = false;
    let mut out = vec![];
    let mut seen = HashSet::new();
    for raw_line in text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() || line.ends_with(':') || line.starts_with('.') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(op) = parts.next() else {
            continue;
        };
        let rest: String = parts.collect::<Vec<_>>().join(" ");
        let ops: Vec<&str> = rest.split(',').map(|s| s.trim()).collect();
        if op == "jal" {
            if a1_holds_a0 {
                if let Some(callee) = ops.first().copied() {
                    if !callee.is_empty() && seen.insert(callee.to_string()) {
                        out.push(callee.to_string());
                    }
                }
            }
            a1_holds_a0 = false;
            continue;
        }
        if (op == "move" && ops.len() == 2 && ops[0] == "$a1" && ops[1] == "$a0")
            || ((op == "or" || op == "addu" || op == "addiu")
                && ops.len() == 3
                && ops[0] == "$a1"
                && ops[1] == "$a0"
                && (ops[2] == "$zero" || ops[2] == "0" || ops[2] == "0x0"))
        {
            a1_holds_a0 = true;
            continue;
        }
        // Any other instruction that writes $a1 clears the flag.
        if let Some(dst) = ops.first().copied() {
            if dst == "$a1" && !op.starts_with('b') && !op.starts_with('s') {
                a1_holds_a0 = false;
            }
        }
    }
    out
}

/// Find the matching `)` for an `(` at `open_idx`.
fn matching_paren(chars: &[char], open_idx: usize) -> Option<usize> {
    if chars.get(open_idx).copied() != Some('(') {
        return None;
    }
    let mut depth = 0i32;
    for i in open_idx..chars.len() {
        match chars[i] {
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

/// Add the missing 2nd argument (`first_param`) to a 1-arg call to `callee`, and convert
/// any local 1-parameter prototype `RET callee(T);` to `RET callee(T, ...);`.
fn add_missing_a1_arg(source: &[char], name: &[char], asm: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let first_param = first_param_name(clean, part.opening)?;
    let callees = asm_callees_with_a1_from_a0(asm);
    if callees.is_empty() {
        return None;
    }
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for callee in &callees {
        let esc = st(&escape(&cs(callee)));
        let call_re = re(&format!(r"(?<![\w.>])\b{esc}[ \t]*\("));
        let mut added_call = false;
        for m in finditer(&call_re, clean, part.opening, part.end) {
            let open_paren = m[1].unwrap() - 1;
            let Some(close_paren) = matching_paren(clean, open_paren) else {
                continue;
            };
            let arg_slice = &clean[open_paren + 1..close_paren];
            let arg_str = st(arg_slice);
            if arg_str.trim().is_empty() {
                continue;
            }
            // Check whether there is already a top-level comma (2+ args).
            let mut depth = 0i32;
            let mut has_comma = false;
            for &c in arg_slice {
                match c {
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => depth -= 1,
                    ',' if depth == 0 => {
                        has_comma = true;
                        break;
                    }
                    _ => {}
                }
            }
            if has_comma {
                continue;
            }
            edits.push((close_paren, close_paren, cs(&format!(", {first_param}"))));
            added_call = true;
        }
        if !added_call {
            continue;
        }
        // If there is a local 1-arg prototype before the function definition, make it variadic.
        let proto_re = re_m(&format!(
            r"^[ \t]*(?:extern[ \t]+)?[^;\n{{]*\b{esc}[ \t]*\(([^;)\n]*)\)[ \t]*;"
        ));
        for m in finditer(&proto_re, clean, 0, part.opening) {
            let params_start = m[2].unwrap();
            let params_end = m[3].unwrap();
            let params_str = st(&clean[params_start..params_end]);
            let trimmed = params_str.trim();
            if trimmed.is_empty() || trimmed == "void" || trimmed.contains("...") || trimmed.contains(',') {
                continue;
            }
            edits.push((params_end, params_end, cs(", ...")));
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|e| e.0);
    let cand = edit(source, &edits);
    (cand != source).then_some(cand)
}

fn fresh_local_name(clean: &[char], start: usize, end: usize) -> String {
    let body = st(&clean[start..end]);
    for cand in ["unscaled_idx", "elem_idx", "__unscaled_idx"] {
        if !body.contains(cand) {
            return cand.to_string();
        }
    }
    "__unscaled_idx_0".to_string()
}

/// Unscale `lhs = expr * K;` (K > 1, `expr` non-trivial) into `s32 idx = expr;` and replace
/// subsequent occurrences of `expr * K` and `lhs` with `(idx * K)`.
fn unscale_stride_local(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let assign_re = re_m(&format!(
        r"^[ \t]*({IDENT})[ \t]*=[ \t]*([^;=\n]+?)[ \t]*\*[ \t]*(0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*[ \t]*;"
    ));
    let mut out = vec![];
    let mut seen: HashSet<Text> = HashSet::new();
    let idx_name = fresh_local_name(clean, part.opening, part.end);

    for m in finditer(&assign_re, clean, part.opening, part.end) {
        let stmt_start = m[0].unwrap();
        let stmt_end = m[1].unwrap();
        let lhs = st(group(clean, &m, 1));
        let expr_raw = st(group(clean, &m, 2)).trim().to_string();
        let stride_str = st(group(clean, &m, 3));
        let Some(stride_val) = parse_const_stride(&stride_str) else {
            continue;
        };
        if stride_val <= 1 || stride_val.is_power_of_two() && stride_val <= 4 {
            // Skip trivial pointer/word strides (2, 4) where element indexing is usually 1D.
            continue;
        }
        // Require a non-trivial expression (contains an operator like `+` or `*`, e.g. 2D grid index).
        if !expr_raw.contains('+') && !expr_raw.contains('*') {
            continue;
        }
        // Verify balanced parentheses in expr_raw.
        let mut depth = 0i32;
        let mut balanced = true;
        for c in expr_raw.chars() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth < 0 {
                        balanced = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if !balanced || depth != 0 {
            continue;
        }
        // Check that lhs is actually read after this statement (and not reassigned immediately).
        let after_slice = &clean[stmt_end..part.end];
        let after_str = st(after_slice);
        let lhs_esc = st(&escape(&cs(&lhs)));
        let lhs_use_re = re(&format!(r"\b{lhs_esc}\b"));
        if finditer(&lhs_use_re, clean, stmt_end, part.end).is_empty() {
            continue;
        }

        // Preserve leading indentation of the assignment statement.
        let stmt_src = st(&source[stmt_start..stmt_end]);
        let indent_len = stmt_src.len() - stmt_src.trim_start_matches([' ', '\t']).len();
        let indent = &stmt_src[..indent_len];

        let mut edits: Vec<(usize, usize, Text)> = vec![];
        // 1. Insert `s32 <idx_name>;` right after the function's opening `{`.
        edits.push((
            part.opening + 1,
            part.opening + 1,
            cs(&format!("\n  s32 {idx_name};")),
        ));
        // 2. Replace `lhs = expr * K;` with `<idx_name> = expr;`.
        edits.push((
            stmt_start,
            stmt_end,
            cs(&format!("{indent}{idx_name} = {expr_raw};")),
        ));
        // 3. In the remainder of the function body, replace duplicated `expr * K` and reads of `lhs`.
        let scaled_pat = format!(
            r"{}[ \t]*\*[ \t]*{}[uUlL]*",
            st(&escape(&cs(&expr_raw))),
            st(&escape(&cs(&stride_str)))
        );
        let scaled_re = re(&scaled_pat);
        let mut covered: Vec<(usize, usize)> = vec![];
        for sm in finditer(&scaled_re, clean, stmt_end, part.end) {
            let s = sm[0].unwrap();
            let e = sm[1].unwrap();
            covered.push((s, e));
            edits.push((s, e, cs(&format!("({idx_name} * {stride_str})"))));
        }
        for lm in finditer(&lhs_use_re, clean, stmt_end, part.end) {
            let s = lm[0].unwrap();
            let e = lm[1].unwrap();
            if covered.iter().any(|&(cs_, ce_)| s >= cs_ && e <= ce_) {
                continue;
            }
            // Stop if lhs is reassigned later.
            let rest = after_str[e - stmt_end..].trim_start();
            if rest.starts_with('=') && !rest.starts_with("==") {
                break;
            }
            edits.push((s, e, cs(&format!("({idx_name} * {stride_str})"))));
        }

        edits.sort_by_key(|e| e.0);
        // Ensure no overlapping edits.
        let mut ok = true;
        for w in edits.windows(2) {
            if w[0].1 > w[1].0 {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        let cand = edit(source, &edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push(cand);
            if out.len() >= LIMIT {
                break;
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let mut out = vec![];
    let mut seen: HashSet<Text> = HashSet::new();
    let mut push = |cand: Text| {
        if cand != source && seen.insert(cand.clone()) && out.len() < LIMIT {
            out.push((cs(FAMILY), cand));
        }
    };

    let unfenced = scaffold_strip::unfence(source, name).filter(|u| u != source);
    let bases: Vec<&[char]> = match unfenced.as_deref() {
        Some(u) => vec![source, u],
        None => vec![source],
    };

    for base in bases {
        let with_arg = add_missing_a1_arg(base, name, asm);
        if let Some(ref wa) = with_arg {
            push(wa.clone());
            for unscaled in unscale_stride_local(wa, name) {
                push(unscaled);
            }
        }
        for unscaled in unscale_stride_local(base, name) {
            push(unscaled);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unscaled_stride_index_vararg.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_C: &str = r#"s32 func_80231A24(void *);
extern void *D_8024E710;
extern char D_80252D7C[];
s32 func_80211984(s32 arg0, f32 arg1, f32 arg2, f32 *arg3, f32 *arg4)
{
  s32 temp_lo;
  s32 temp_lo_2;
  void *temp_v1;
  *arg3 = arg1;
  *arg4 = arg2;
  temp_v1 = *((s32 *) ((*((s32 *) (((char *) D_8024E710) + 4))) + (arg0 * 4)));
  if (temp_v1 == NULL)
  {
    func_80231A24(D_80252D7C);
    return 0;
  }
  temp_lo = ((s32) (arg1 - (*((f32 *) (((char *) temp_v1) + 0))))) / ((s32) (*((f32 *) (((char *) temp_v1) + 0x1C))));
  temp_lo_2 = ((s32) (arg2 - (*((f32 *) (((char *) temp_v1) + 4))))) / ((s32) (*((f32 *) (((char *) temp_v1) + 0x20))));
  do { if ((((temp_lo >= ((s32) (*((u8 *) (((char *) temp_v1) + 0x18))))) || (temp_lo < 0)) || (temp_lo_2 >= ((s32) (*((u8 *) (((char *) temp_v1) + 0x19)))))) || (temp_lo_2 < 0))
  {
    return 0;
  } } while (0);
  arg0 = ((((unsigned) (*((u8 *) (((char *) temp_v1) + 0x18)))) * temp_lo_2) + temp_lo) * 0x4C;
  *arg3 = *((f32 *) (((char *) ((((((unsigned) (*((u8 *) (((char *) temp_v1) + 0x18)))) * temp_lo_2) + temp_lo) * 0x4C) + (*((s32 *) (((char *) temp_v1) + 0x28))))) + 0x30));
  *arg4 = *((f32 *) (((char *) ((*((s32 *) (((char *) temp_v1) + 0x28))) + arg0)) + 0x34));
  return 1;
}
"#;

    const SAMPLE_ASM: &str = r#"glabel func_80211984
  or $a1, $a0, $zero
  lw $t9, 0x4($t8)
  addu $t2, $t9, $t1
  lw $v1, 0x0($t2)
  bnel $v1, $zero, .L802119E4
  lwc1 $ft0, 0x0($v1)
  lui $a0, %hi(D_80252D7C)
  jal func_80231A24
  addiu $a0, $a0, %lo(D_80252D7C)
"#;

    #[test]
    fn emits_combined_unfenced_vararg_and_unscaled_idx() {
        let out = variants(&cs(SAMPLE_C), &cs("func_80211984"), &cs(SAMPLE_ASM));
        assert!(
            out.iter().any(|(_, c)| {
                let s = st(c);
                !s.contains("do {")
                    && s.contains("s32 func_80231A24(void *, ...);")
                    && s.contains("func_80231A24(D_80252D7C, arg0);")
                    && s.contains("s32 unscaled_idx;")
                    && s.contains("unscaled_idx = ((((unsigned)")
                    && s.contains("(unscaled_idx * 0x4C)")
            }),
            "expected combined unfenced + vararg + unscaled_idx child, got {} children",
            out.len()
        );
    }
}
