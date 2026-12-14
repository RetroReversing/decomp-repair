//! Stage a cluster of float field loads feeding consecutive subtractions into separate plain
//! `f32` locals before the subtractions, and fold any repeated `(load - rhs) * dest` product
//! back to `dest * dest`.
//!
//! Under IDO 7.1 `-O2`, 2D/3D vector differences (`dx = p->x - tx; dy = p->y - ty; dz = p->z - tz;`)
//! allocate rotating float temporary registers (`$f0`, `$f2`, `$f4`, `$f6`, `$f8`, `$f10`, `$f12`,
//! `$f14`, `$f16`) in load order. When m2c or an earlier repair mixes `volatile` pre-loads,
//! in-place `-=` updates (`dy = *(volatile f32 *)(...); dy -= ty;`), and inline loads
//! (`dx = *(f32 *)(...) - tx;`), IDO ties the pre-loaded value to the difference's destination
//! register (`$f14`) and shifts every float register across the join block. Worse, when a later
//! expression duplicates `(load - tx) * dx` instead of `dx * dx`, fixing either the load staging
//! or the square alone scores worse (50 -> 278 and 50 -> 60 respectively), so single-step search
//! cannot cross the valley.
//!
//! This family recognizes a contiguous run of 2-3 float pre-loads and subtractions in a block,
//! strips `volatile` from the loads, orders the loads by ascending struct offset when they share
//! a base pointer, stages every load into a separate `f32` local (reusing any dead pre-load
//! temporary in the cluster), emits the `dest = load_local - rhs;` subtractions separately, and
//! folds any matching `(load - rhs) * dest` (or `dest * (load - rhs)`) back to `dest * dest`.
//!
//! Measured on `aero-fighters-assaul` `func_802D3F44` (`ido-7.1 -O2 -mips2 -G 0 -non_shared
//! -Xcpluscomm -Wab,-r4300_mul -woff 649,838,712`, 53 insns): from the saved best (score 50,
//! 10 float regalloc diffs), staging the 0x5C/0x60/0x64 loads into separate `f32` locals while
//! folding `((*(f32 *)((s8 *)arg0 + 0x5C)) - sp40) * sp34` to `sp34 * sp34` drops 50 -> 14
//! (eliminating all 10 float register mismatches; the remaining stack offset shift is then closed
//! by dropping redundant locals and placing the first staged local before `sp40` to reach 0).

use super::arm_block_support::{brace_pairs, statements};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, slice};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_diff_load_stage",
    families: &["float_diff_load_stage"],
    needs: &["source", "name"],
    order: 168,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_diff_load_stage";
const LIMIT: usize = 6;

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

/// Strip outer balanced parentheses from an ASCII string.
fn unwrap_parens(s: &str) -> &str {
    let mut cur = s.trim();
    loop {
        if !(cur.starts_with('(') && cur.ends_with(')')) {
            return cur;
        }
        let chars: Vec<char> = cur.chars().collect();
        if close_paren(&chars, 0) == Some(chars.len()) {
            cur = cur[1..cur.len() - 1].trim();
        } else {
            return cur;
        }
    }
}

/// Strip `volatile` from a `*(volatile f32 *)...` dereference expression.
fn strip_volatile(expr: &str) -> String {
    let mut out = expr.to_string();
    for pat in ["volatile f32", "volatile float"] {
        let rep = if pat.ends_with("f32") { "f32" } else { "float" };
        out = out.replace(pat, rep);
    }
    out
}

/// Parse a `*( [volatile] f32 *)((s8 *)BASE + OFF)` load, returning `(base, offset)`.
fn parse_f32_field_load(expr: &str) -> Option<(String, i64)> {
    let inner = unwrap_parens(expr);
    let chars: Vec<char> = inner.chars().collect();
    let pat = re(&format!(
        r"^\*\s*\(\s*(?:volatile\s+)?(?:f32|float)\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*({IDENT})\s*\+\s*(0x[0-9a-fA-F]+|\d+)\s*\)$"
    ));
    let m = pat.match_at(&chars, 0)?;
    if m[1] != Some(chars.len()) {
        return None;
    }
    let base = st(group(&chars, &m, 1));
    let off_s = st(group(&chars, &m, 2));
    let off = if let Some(hex) = off_s.strip_prefix("0x").or_else(|| off_s.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()?
    } else {
        off_s.parse::<i64>().ok()?
    };
    Some((base, off))
}

#[derive(Clone)]
struct PreLoad {
    var: String,
    load_expr: String,
    base: String,
    offset: i64,
    was_volatile: bool,
}

#[derive(Clone)]
struct SubEntry {
    dest: String,
    load_expr: String,
    base: String,
    offset: i64,
    rhs: String,
    reusable_temp: Option<String>,
    needs_rewrite: bool,
}

/// Split `lhs - rhs` at top-level `-` (not inside parens and not unary).
fn split_top_sub(expr: &str) -> Option<(&str, &str)> {
    let bytes = expr.as_bytes();
    let mut depth = 0i32;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'-' if depth == 0 && i > 0 => {
                // Skip `->`
                if i + 1 < bytes.len() && bytes[i + 1] == b'>' {
                    continue;
                }
                let lhs = expr[..i].trim();
                let rhs = expr[i + 1..].trim();
                if !lhs.is_empty() && !rhs.is_empty() {
                    return Some((lhs, rhs));
                }
            }
            _ => {}
        }
    }
    None
}

fn indent_at(source: &[char], pos: usize) -> String {
    let line_start = (0..pos)
        .rev()
        .find(|&i| source[i] == '\n')
        .map(|i| i + 1)
        .unwrap_or(0);
    let mut i = line_start;
    while i < pos && (source[i] == ' ' || source[i] == '\t') {
        i += 1;
    }
    st(slice(source, line_start, i))
}

/// Find the position just after the last local declaration in the function body (or right after `{`).
fn decl_insert_pos(clean: &[char], part: &View) -> usize {
    let open = part.opening + 1;
    let body = slice(clean, open, part.end.saturating_sub(1));
    let decl_re = re(&format!(
        r"(?m)^[ \t]*(?:(?:unsigned|signed|const|volatile|struct)\s+)*(?:f32|f64|float|double|s32|u32|s16|u16|s8|u8|int|void|M2C_UNK\w*)\s+\*?\s*{IDENT}(?:\s*\[[^\]]*\])?\s*;"
    ));
    let mut last_end = open;
    for m in finditer(&decl_re, body, 0, body.len()) {
        if let Some(e) = m[1] {
            last_end = open + e;
        }
    }
    last_end
}

fn first_f32_decl_pos(clean: &[char], part: &View) -> Option<usize> {
    let open = part.opening + 1;
    let body = slice(clean, open, part.end.saturating_sub(1));
    let decl_re = re(&format!(r"(?m)^[ \t]*(?:f32|float)\s+{IDENT}\s*;"));
    let m = decl_re.search(body, 0)?;
    Some(open + m[0]?)
}

fn fresh_name(clean_text: &str, base: &str) -> String {
    if !word_in(base, clean_text) {
        return base.to_string();
    }
    for i in 0..32 {
        let cand = format!("{base}_{i}");
        if !word_in(&cand, clean_text) {
            return cand;
        }
    }
    format!("{base}_x")
}

/// Normalize whitespace for matching a repeated `(load - rhs)` expression in the tail.
fn compact_ws(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Replace any occurrence of `((load_expr - rhs) * dest)` or `(dest * (load_expr - rhs))`
/// in `tail` with `(dest * dest)`.
fn fold_duplicate_square(
    source: &[char],
    tail_lo: usize,
    tail_hi: usize,
    entry: &SubEntry,
) -> Vec<(usize, usize, Text)> {
    let tail = st(slice(source, tail_lo, tail_hi));
    let want_sub = compact_ws(&format!("{}-{}", entry.load_expr, entry.rhs));
    let want_sub_unwrapped = compact_ws(&format!(
        "{}-{}",
        unwrap_parens(&entry.load_expr),
        entry.rhs
    ));
    let dest = &entry.dest;
    let mut edits = vec![];
    let bytes = tail.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'*' {
            // Check right operand for `dest`
            let right = tail[i + 1..].trim_start();
            let right_off = tail.len() - right.len();
            if right.starts_with(dest.as_str()) {
                let after_dest = right_off + dest.len();
                let boundary = after_dest >= bytes.len()
                    || !(bytes[after_dest].is_ascii_alphanumeric() || bytes[after_dest] == b'_');
                if boundary {
                    // Walk backwards from `i` over whitespace to find a balanced `(...)`
                    let mut end = i;
                    while end > 0 && bytes[end - 1].is_ascii_whitespace() {
                        end -= 1;
                    }
                    if end > 0 && bytes[end - 1] == b')' {
                        let mut depth = 0i32;
                        let mut start = end;
                        while start > 0 {
                            start -= 1;
                            if bytes[start] == b')' {
                                depth += 1;
                            } else if bytes[start] == b'(' {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                        }
                        if depth == 0 {
                            let inner = unwrap_parens(&tail[start..end]);
                            let cmp = compact_ws(inner);
                            if cmp == want_sub || cmp == want_sub_unwrapped {
                                // Convert byte offsets in `tail` to char offsets
                                let c_start = tail[..start].chars().count();
                                let c_end = tail[..end].chars().count();
                                edits.push((tail_lo + c_start, tail_lo + c_end, cs(dest)));
                                i = after_dest;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    edits
}

fn find_clusters(source: &[char], part: &View) -> Vec<Text> {
    let clean = &part.clean;
    let clean_text = st(slice(clean, part.opening, part.end));
    let Some(pairs) = brace_pairs(clean, part.opening as isize, part.end as isize).flatten() else {
        return vec![];
    };
    let assign_re = re(&format!(r"^({IDENT})\s*=\s*(.+);$"));
    let subeq_re = re(&format!(r"^({IDENT})\s*-=\s*(.+);$"));

    let mut out: Vec<Text> = vec![];

    for (open, close) in pairs {
        let Some(stmts) = statements(clean, (open + 1) as isize, close as isize) else {
            continue;
        };
        if stmts.len() < 2 {
            continue;
        }
        let mut idx = 0;
        while idx < stmts.len() {
            // Try to grow a contiguous cluster of pre-loads and subtractions starting at `idx`.
            let mut preloads: Vec<PreLoad> = vec![];
            let mut subs: Vec<SubEntry> = vec![];
            let mut j = idx;
            while j < stmts.len() {
                let (s_lo, s_hi) = stmts[j];
                let s_txt = st(slice(clean, s_lo, s_hi));
                let s_trim = s_txt.trim();
                let s_chars: Vec<char> = s_trim.chars().collect();
                if let Some(m) = subeq_re.match_at(&s_chars, 0) {
                    if m[1] == Some(s_chars.len()) {
                        let dest = st(group(&s_chars, &m, 1));
                        let rhs = st(group(&s_chars, &m, 2)).trim().to_string();
                        if let Some(pos) = preloads.iter().position(|p| p.var == dest) {
                            let pl = preloads.remove(pos);
                            subs.push(SubEntry {
                                dest,
                                load_expr: pl.load_expr,
                                base: pl.base,
                                offset: pl.offset,
                                rhs,
                                reusable_temp: None,
                                needs_rewrite: true,
                            });
                            j += 1;
                            continue;
                        }
                    }
                    break;
                }
                if let Some(m) = assign_re.match_at(&s_chars, 0) {
                    if m[1] == Some(s_chars.len()) {
                        let lhs = st(group(&s_chars, &m, 1));
                        let rhs_raw = st(group(&s_chars, &m, 2)).trim().to_string();
                        // Case A: pre-load `var = *( [volatile] f32 *)((s8 *)base + off);`
                        if let Some((base, offset)) = parse_f32_field_load(&rhs_raw) {
                            let was_volatile = rhs_raw.contains("volatile");
                            let clean_load = strip_volatile(&rhs_raw);
                            preloads.push(PreLoad {
                                var: lhs,
                                load_expr: clean_load,
                                base,
                                offset,
                                was_volatile,
                            });
                            j += 1;
                            continue;
                        }
                        // Case B: subtraction `dest = a - b;`
                        if let Some((a, b)) = split_top_sub(&rhs_raw) {
                            let a_trim = a.trim();
                            let b_trim = b.trim();
                            // B1: `a` is an inline f32 field load
                            if let Some((base, offset)) = parse_f32_field_load(a_trim) {
                                let clean_load = strip_volatile(a_trim);
                                subs.push(SubEntry {
                                    dest: lhs,
                                    load_expr: clean_load,
                                    base,
                                    offset,
                                    rhs: b_trim.to_string(),
                                    reusable_temp: None,
                                    needs_rewrite: true,
                                });
                                j += 1;
                                continue;
                            }
                            // B2: `a` is a previously pre-loaded local
                            if let Some(pos) = preloads.iter().position(|p| p.var == a_trim) {
                                let pl = preloads.remove(pos);
                                let reusable = if pl.var != lhs { Some(pl.var) } else { None };
                                subs.push(SubEntry {
                                    dest: lhs,
                                    load_expr: pl.load_expr,
                                    base: pl.base,
                                    offset: pl.offset,
                                    rhs: b_trim.to_string(),
                                    reusable_temp: reusable,
                                    needs_rewrite: pl.was_volatile,
                                });
                                j += 1;
                                continue;
                            }
                        }
                    }
                }
                break;
            }

            if preloads.is_empty() && subs.len() >= 2 && subs.len() <= 4 {
                let first_base = &subs[0].base;
                let same_base = subs.iter().all(|s| &s.base == first_base);
                let any_change = subs.iter().any(|s| s.needs_rewrite);
                if same_base && any_change {
                    let cluster_lo = stmts[idx].0;
                    let cluster_hi = stmts[j - 1].1;
                    let indent = indent_at(source, cluster_lo);

                    // Sort entries by ascending struct offset so loads occur in field order.
                    let mut ordered = subs.clone();
                    ordered.sort_by_key(|e| e.offset);

                    // Assign a separate staging local to each load, reusing any pre-load temp
                    // that is dead after the cluster.
                    let tail_after = st(slice(clean, cluster_hi, part.end.saturating_sub(1)));
                    let mut load_vars: Vec<String> = vec![];
                    let mut new_decls: Vec<String> = vec![];
                    let mut used_names = clean_text.clone();
                    for (k, e) in ordered.iter().enumerate() {
                        if let Some(ref tmp) = e.reusable_temp {
                            if !word_in(tmp, &tail_after) && !load_vars.contains(tmp) {
                                load_vars.push(tmp.clone());
                                continue;
                            }
                        }
                        let nm = fresh_name(&used_names, &format!("__fld_{k}"));
                        used_names.push(' ');
                        used_names.push_str(&nm);
                        new_decls.push(nm.clone());
                        load_vars.push(nm);
                    }

                    // Build replacement statements: all loads first, then all subtractions.
                    let mut lines: Vec<String> = vec![];
                    for (lv, e) in load_vars.iter().zip(ordered.iter()) {
                        lines.push(format!("{lv} = {};", e.load_expr));
                    }
                    for (lv, e) in load_vars.iter().zip(ordered.iter()) {
                        lines.push(format!("{} = {lv} - {};", e.dest, e.rhs));
                    }
                    let repl = lines.join(&format!("\n{indent}"));

                    // Collect any duplicate `(load - rhs) * dest` folds in the tail.
                    let mut fold_edits: Vec<(usize, usize, Text)> = vec![];
                    for e in &ordered {
                        fold_edits.extend(fold_duplicate_square(source, cluster_hi, part.end, e));
                    }

                    // Emit variant 1: declarations at top of f32 decls (or end of decls) + folded squares.
                    let decl_indent = indent_at(source, decl_insert_pos(clean, part));
                    let decl_str: String = new_decls
                        .iter()
                        .map(|d| format!("\n{decl_indent}f32 {d};"))
                        .collect();

                    let mut emit_with = |ins_pos: usize, with_fold: bool| {
                        let mut edits: Vec<(usize, usize, Text)> = vec![];
                        if !new_decls.is_empty() {
                            edits.push((ins_pos, ins_pos, cs(&decl_str)));
                        }
                        edits.push((cluster_lo, cluster_hi, cs(&repl)));
                        if with_fold {
                            edits.extend(fold_edits.clone());
                        }
                        let t = edit(source, &edits);
                        if t != source && !out.contains(&t) {
                            out.push(t);
                        }
                    };

                    let end_decl = decl_insert_pos(clean, part);
                    if !fold_edits.is_empty() {
                        emit_with(end_decl, true);
                    }
                    emit_with(end_decl, false);

                    // Also try placing the first new decl before the first f32 local (for IDO frame layout).
                    if let Some(first_f32) = first_f32_decl_pos(clean, part) {
                        if first_f32 != end_decl && !new_decls.is_empty() {
                            let f32_indent = indent_at(source, first_f32);
                            let first_decl = format!("{f32_indent}f32 {};\n", new_decls[0]);
                            let rest_decl: String = new_decls[1..]
                                .iter()
                                .map(|d| format!("\n{decl_indent}f32 {d};"))
                                .collect();
                            let mut edits: Vec<(usize, usize, Text)> = vec![
                                (first_f32, first_f32, cs(&first_decl)),
                                (cluster_lo, cluster_hi, cs(&repl)),
                            ];
                            if !rest_decl.is_empty() {
                                edits.push((end_decl, end_decl, cs(&rest_decl)));
                            }
                            if !fold_edits.is_empty() {
                                edits.extend(fold_edits.clone());
                            }
                            let t = edit(source, &edits);
                            if t != source && !out.contains(&t) {
                                out.push(t);
                            }
                        }
                    }

                    if out.len() >= LIMIT {
                        return out;
                    }
                    idx = j;
                    continue;
                }
            }
            idx += 1;
        }
    }

    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    find_clusters(source, &part)
        .into_iter()
        .take(LIMIT)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_diff_load_stage.variants" => {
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
    fn stages_vec3_loads_and_folds_duplicate_square() {
        let src = "\
f32 func_8022AA40(f32, f32);
f32 func_8022ADA8(f32, f32);
f32 func_802D3F44(void *arg0) {
  f32 temp_fa1;
  f32 temp_ft4;
  f32 sp40;
  f32 sp3C;
  f32 sp38;
  f32 sp34;
  f32 var_fv0;
  f32 temp;
  temp_fa1 = (*(volatile f32 *)((s8 *)arg0 + 0x60));
  temp = *(volatile f32 *)((s8 *)arg0 + 0x64);
  sp34 = (*(f32 *)((s8 *)arg0 + 0x5C)) - sp40;
  temp_fa1 -= sp3C;
  temp_ft4 = temp - sp38;
  if ((*(u8 *)((s8 *)arg0 + 0x1C)) != 0) {
    var_fv0 = func_8022ADA8(sp34, temp_fa1);
  } else {
    var_fv0 = func_8022AA40((((*(f32 *)((s8 *)arg0 + 0x5C)) - sp40) * sp34) + (temp_fa1 * temp_fa1) + (temp_ft4 * temp_ft4), temp_fa1);
  }
  return var_fv0;
}
";
        let out = run(src, "func_802D3F44");
        assert!(!out.is_empty(), "expected variants");
        let v = &out[0];
        assert!(v.contains("__fld_0 = (*(f32 *)((s8 *)arg0 + 0x5C));"), "{v}");
        assert!(v.contains("__fld_1 = (*(f32 *)((s8 *)arg0 + 0x60));"), "{v}");
        assert!(v.contains("temp = *(f32 *)((s8 *)arg0 + 0x64);"), "{v}");
        assert!(v.contains("sp34 = __fld_0 - sp40;"), "{v}");
        assert!(v.contains("temp_fa1 = __fld_1 - sp3C;"), "{v}");
        assert!(v.contains("temp_ft4 = temp - sp38;"), "{v}");
        assert!(v.contains("(sp34 * sp34)"), "{v}");
        assert!(!v.contains("volatile"), "{v}");
    }

    #[test]
    fn skips_already_staged_non_volatile_cluster() {
        let src = "\
f32 f(void *arg0, f32 a, f32 b) {
  f32 x;
  f32 y;
  f32 dx;
  f32 dy;
  x = *(f32 *)((s8 *)arg0 + 0x10);
  y = *(f32 *)((s8 *)arg0 + 0x14);
  dx = x - a;
  dy = y - b;
  return dx + dy;
}
";
        assert!(run(src, "f").is_empty());
    }
}
