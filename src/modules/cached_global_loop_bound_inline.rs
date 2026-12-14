//! Rust-only repair: inline a local that caches a scalar global loop bound across a loop
//! (including post-modification refreshes `cnt = G;`), and optionally unify that local when
//! a disjoint `if`/`else` arm also reused it as a loop counter.
//!
//! Under IDO 7.1 (`-O2`), caching a global count in a local `cnt = gActiveEntityCount;` in
//! one branch while reusing `cnt` as the loop index in the sibling branch ties the two
//! live ranges together and shifts the register allocation (`$a0`/`$t0` vs `$v1`/`$a0`).
//! Inlining `cnt` back to `gActiveEntityCount` (35 -> 25) and unifying the sibling branch's
//! loop counter with the other branch's counter closes 35 -> 0 in one step.

use super::integer_repair_support::{decl_regex, edit, view, IDENT, INTEGER};
use super::pattern_repairs::{close, close_paren, finditer, group, re, slice, Edit};
use super::{cs, escape, RustRepairMeta};
use std::collections::{HashMap, HashSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cached_global_loop_bound_inline",
    families: &["cached_global_loop_bound_inline"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cached_global_loop_bound_inline";

fn to_string(chars: &[char]) -> String {
    chars.iter().collect()
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_word_at(clean: &[char], start: usize, end: usize) -> bool {
    let left_ok = start == 0 || !is_ident_char(clean[start - 1]);
    let right_ok = end >= clean.len() || !is_ident_char(clean[end]);
    let not_member = start == 0 || {
        let mut p = start;
        while p > 0 && clean[p - 1].is_whitespace() {
            p -= 1;
        }
        p == 0 || (clean[p - 1] != '.' && !(p >= 2 && clean[p - 2] == '-' && clean[p - 1] == '>'))
    };
    left_ok && right_ok && not_member
}

fn find_word_occurrences(clean: &[char], start: usize, end: usize, name: &str) -> Vec<(usize, usize)> {
    let pat = re(&format!(r"\b{}\b", to_string(&escape(&cs(name)))));
    let mut out = vec![];
    for m in finditer(&pat, clean, start, end) {
        let s = m[0].unwrap();
        let e = m[1].unwrap();
        if is_word_at(clean, s, e) {
            out.push((s, e));
        }
    }
    out
}

fn skip_ws(clean: &[char], mut i: usize, end: usize) -> usize {
    while i < end && clean[i].is_whitespace() {
        i += 1;
    }
    i
}

fn is_loop_counter_in(clean: &[char], start: usize, end: usize, var: &str) -> bool {
    let v = to_string(&escape(&cs(var)));
    let init_re = re(&format!(r"(?<![\w.>]){v}\s*=\s*0\s*;"));
    let step_re = re(&format!(r"(?<![\w.>])(?:{v}\s*(?:\+\+|\+=\s*1\b)|\+\+\s*{v}\b)"));
    let region = slice(clean, start, end);
    init_re.search(region, 0).is_some() && step_re.search(region, 0).is_some()
}

fn expand_line_span(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let mut s = start;
    while s > 0 && (source[s - 1] == ' ' || source[s - 1] == '\t') {
        s -= 1;
    }
    let mut e = end;
    while e < source.len() && (source[e] == ' ' || source[e] == '\t') {
        e += 1;
    }
    if e < source.len() && source[e] == '\n' {
        e += 1;
    } else if s > 0 && source[s - 1] == '\n' {
        s = start;
    }
    (s, e)
}

fn is_unsigned_word_type(ty: &str) -> bool {
    let norm: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    matches!(norm.as_str(), "u32" | "unsigned int" | "unsigned" | "unsigned long")
}

fn is_signed_word_type(ty: &str) -> bool {
    let norm: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    matches!(norm.as_str(), "s32" | "int" | "signed int" | "signed" | "long" | "signed long")
}

/// Inspect `(arm_open, arm_close)` for a local `var` that is only ever assigned from a
/// single global `glob` (`var = glob;` or `var = (T) glob;`), never incremented/mutated,
/// and used in a loop/bound comparison. Returns `(glob, edits_in_arm)` if valid.
fn analyze_cached_global_arm(
    source: &[char],
    clean: &[char],
    arm_open: usize,
    arm_close: usize,
    var: &str,
    var_type: &str,
    extern_globals: &HashMap<String, String>,
) -> Option<(String, Vec<Edit>)> {
    let region = slice(clean, arm_open, arm_close);
    // Must contain a loop construct.
    if re(r"\b(?:do|while|for)\b").search(region, 0).is_none() {
        return None;
    }

    let v = to_string(&escape(&cs(var)));
    // Must not increment/decrement/compound-assign `var` in this arm.
    let mut_re = re(&format!(
        r"(?<![\w.>])(?:{v}\s*(?:\+\+|--|[+\-*/%&|^]=|<<=|>>=)|(?:\+\+|--)\s*{v}\b)"
    ));
    if mut_re.search(region, 0).is_some() {
        return None;
    }

    // Find every plain assignment `var = ...;` in this arm.
    let any_assign_re = re(&format!(r"(?<![\w.>]){v}\s*=(?!=)\s*([^;]+);"));
    let glob_rhs_re = re(&format!(
        r"^(?:\(\s*(?:{INTEGER})\s*\)\s*)?({IDENT})$"
    ));

    let mut glob_name: Option<String> = None;
    let mut assign_spans: Vec<(usize, usize)> = vec![];
    for m in finditer(&any_assign_re, clean, arm_open, arm_close) {
        let s = m[0].unwrap();
        let e = m[1].unwrap();
        let rhs_raw = to_string(group(clean, &m, 1));
        let rhs = rhs_raw.trim();
        let rhs_chars = cs(rhs);
        let Some(gm) = glob_rhs_re.match_at(&rhs_chars, 0) else {
            return None;
        };
        let g = to_string(group(&rhs_chars, &gm, 1));
        if !(extern_globals.contains_key(&g) || re(r"^D_[0-9A-Fa-f]{8}$").match_at(&cs(&g), 0).is_some()) {
            return None;
        }
        if let Some(prev) = &glob_name {
            if prev != &g {
                return None;
            }
        } else {
            glob_name = Some(g);
        }
        assign_spans.push((s, e));
    }

    let glob = glob_name?;
    if assign_spans.is_empty() {
        return None;
    }

    // Must be used in at least one comparison (`<`, `<=`, `>`, `>=`, `==`, `!=`) in this arm.
    let cmp_re = re(&format!(
        r"(?:(?:<=|>=|<|>|==|!=)\s*(?:\(\s*(?:{INTEGER})\s*\)\s*)?{v}\b|\b{v}\s*(?:<=|>=|<|>|==|!=))"
    ));
    if cmp_re.search(region, 0).is_none() {
        return None;
    }

    let repl = if is_signed_word_type(var_type)
        && extern_globals
            .get(&glob)
            .is_some_and(|gt| is_unsigned_word_type(gt))
    {
        format!("((s32) {glob})")
    } else {
        glob.clone()
    };

    let mut edits: Vec<Edit> = vec![];
    for &(s, e) in &assign_spans {
        let (ls, le) = expand_line_span(source, s, e);
        edits.push((ls, le, vec![]));
    }
    for (s, e) in find_word_occurrences(clean, arm_open, arm_close, var) {
        if assign_spans.iter().any(|&(as_, ae)| s >= as_ && e <= ae) {
            continue;
        }
        edits.push((s, e, cs(&repl)));
    }
    if edits.is_empty() {
        return None;
    }
    Some((glob, edits))
}

fn find_if_else_pairs(clean: &[char], start: usize, end: usize) -> Vec<((usize, usize), (usize, usize))> {
    let if_re = re(r"\bif\s*\(");
    let mut pairs = vec![];
    for m in finditer(&if_re, clean, start, end) {
        let lparen = m[1].unwrap() - 1;
        let Some(rparen) = close_paren(clean, lparen) else {
            continue;
        };
        let then_open = skip_ws(clean, rparen + 1, end);
        if then_open >= end || clean[then_open] != '{' {
            continue;
        }
        let Some(then_close) = close(clean, then_open, '{', '}') else {
            continue;
        };
        let after_then = skip_ws(clean, then_close + 1, end);
        if after_then + 4 > end {
            continue;
        }
        if slice(clean, after_then, after_then + 4) != ['e', 'l', 's', 'e'] {
            continue;
        }
        if after_then + 4 < end && is_ident_char(clean[after_then + 4]) {
            continue;
        }
        let else_open = skip_ws(clean, after_then + 4, end);
        if else_open >= end || clean[else_open] != '{' {
            continue;
        }
        let Some(else_close) = close(clean, else_open, '{', '}') else {
            continue;
        };
        pairs.push(((then_open, then_close + 1), (else_open, else_close + 1)));
    }
    pairs
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen: HashSet<Vec<char>> = HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Collect extern scalar globals declared before the function.
    let ext_re = re(&format!(
        r"\bextern\s+(?:const\s+|volatile\s+)?({INTEGER})\s+({IDENT})\s*;"
    ));
    let mut extern_globals: HashMap<String, String> = HashMap::new();
    for m in finditer(&ext_re, clean, 0, part.opening) {
        let ty = to_string(group(clean, &m, 1));
        let g = to_string(group(clean, &m, 2));
        extern_globals.insert(g, ty);
    }

    // Collect integer locals declared in the function body.
    let d_re = decl_regex();
    let mut locals: Vec<(String, String, usize, usize)> = vec![];
    for m in finditer(&d_re, clean, part.opening, part.end) {
        let ty = to_string(group(clean, &m, 1));
        let v = to_string(group(clean, &m, 2));
        let ds = m[0].unwrap();
        let de = m[1].unwrap();
        if locals.iter().any(|(n, _, _, _)| n == &v) {
            continue;
        }
        let addr_re = re(&format!(r"(?<![\w.>])&\s*{}\b", to_string(&escape(&cs(&v)))));
        if addr_re.search(slice(clean, part.opening, part.end), 0).is_some() {
            continue;
        }
        locals.push((v, ty, ds, de));
    }

    if locals.is_empty() {
        return vec![];
    }

    let pairs = find_if_else_pairs(clean, part.opening, part.end);

    for (var, var_type, decl_s, decl_e) in &locals {
        let all_var_occ = find_word_occurrences(clean, part.opening, part.end, var);

        // 1. Check each arm of any if/else pair.
        for &(then_arm, else_arm) in &pairs {
            for (arm, other) in [(then_arm, else_arm), (else_arm, then_arm)] {
                let Some((_glob, arm_edits)) = analyze_cached_global_arm(
                    source,
                    clean,
                    arm.0,
                    arm.1,
                    var,
                    var_type,
                    &extern_globals,
                ) else {
                    continue;
                };

                // Variant A: inline cached global bound in `arm` only.
                push(edit(source, &arm_edits));

                // Variant B: if `other` uses `var` as a loop counter and `arm` has its own
                // loop counter `other_i` unused in `other`, unify `var` -> `other_i` in `other`.
                if is_loop_counter_in(clean, other.0, other.1, var) {
                    for (cand_i, _, _, _) in &locals {
                        if cand_i == var {
                            continue;
                        }
                        if !is_loop_counter_in(clean, arm.0, arm.1, cand_i) {
                            continue;
                        }
                        if !find_word_occurrences(clean, other.0, other.1, cand_i).is_empty() {
                            continue;
                        }
                        let mut combined = arm_edits.clone();
                        for (s, e) in find_word_occurrences(clean, other.0, other.1, var) {
                            combined.push((s, e, cs(cand_i)));
                        }
                        let used_elsewhere = all_var_occ.iter().any(|&(s, e)| {
                            !(s >= *decl_s && e <= *decl_e)
                                && !(s >= arm.0 && e <= arm.1)
                                && !(s >= other.0 && e <= other.1)
                        });
                        if !used_elsewhere {
                            let (lds, lde) = expand_line_span(source, *decl_s, *decl_e);
                            combined.push((lds, lde, vec![]));
                        }
                        push(edit(source, &combined));
                    }
                }
            }
        }

        // 2. Also check the whole function body when the cached global bound isn't inside an if/else.
        if let Some((_glob, mut body_edits)) = analyze_cached_global_arm(
            source,
            clean,
            part.opening,
            part.end,
            var,
            var_type,
            &extern_globals,
        ) {
            body_edits.retain(|&(s, e, _)| !(s >= *decl_s && e <= *decl_e));
            let (lds, lde) = expand_line_span(source, *decl_s, *decl_e);
            body_edits.push((lds, lde, vec![]));
            push(edit(source, &body_edits));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cached_global_loop_bound_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
extern u16 *gActiveEntityIds;
extern u16 gActiveEntityCount;
void func_8021B838(s32 arg0, s32 arg1)
{
  s32 __repair_phase_i;
  s32 cnt;
  s32 j;
  if (arg1 & 4)
  {
    cnt = 0;
    if (((s32) gActiveEntityCount) > 0)
    {
      do
      {
        if (arg0 == gActiveEntityIds[cnt])
        {
          break;
        }
        cnt++;
      }
      while (cnt < ((s32) gActiveEntityCount));
    }
    if (cnt == ((s32) gActiveEntityCount))
    {
      gActiveEntityIds[cnt] = arg0;
      gActiveEntityCount++;
    }
  }
  else
  {
    cnt = gActiveEntityCount;
    __repair_phase_i = 0;
    if (cnt > 0)
    {
      do
      {
        if (arg0 == gActiveEntityIds[__repair_phase_i])
        {
          j = __repair_phase_i;
          if (__repair_phase_i < cnt)
          {
            do
            {
              gActiveEntityIds[j] = gActiveEntityIds[j + 1];
              j++;
            } while (j < ((s32) gActiveEntityCount));
          }
          gActiveEntityCount--;
          cnt = gActiveEntityCount;
        }
        __repair_phase_i++;
      }
      while (__repair_phase_i < cnt);
    }
  }
}
";

    #[test]
    fn inlines_cached_global_bound_and_unifies_sibling_counter() {
        let src = cs(SAMPLE);
        let res = variants(&src, &cs("func_8021B838"));
        let texts: Vec<String> = res.iter().map(|(_, t)| to_string(t)).collect();
        // Variant A: inlined cnt -> gActiveEntityCount in else arm only.
        assert!(
            texts.iter().any(|t| {
                !t.contains("cnt = gActiveEntityCount;")
                    && t.contains("if (gActiveEntityCount > 0)")
                    && t.contains("while (__repair_phase_i < gActiveEntityCount)")
                    && t.contains("cnt = 0;")
            }),
            "expected Variant A (inline cached global only); got:\n{texts:#?}"
        );
        // Variant B: inlined cnt in else arm AND unified cnt -> __repair_phase_i in if arm.
        assert!(
            texts.iter().any(|t| {
                !t.contains("cnt")
                    && t.contains("if (gActiveEntityCount > 0)")
                    && t.contains("if (__repair_phase_i == ((s32) gActiveEntityCount))")
            }),
            "expected Variant B (inline + unify sibling counter); got:\n{texts:#?}"
        );
    }

    #[test]
    fn skips_when_local_is_incremented_in_same_arm() {
        let src = cs(
            "extern u16 gCount;\nvoid f(void) {\n  s32 n;\n  n = gCount;\n  do { n++; } while (n < 10);\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty(), "should not inline a mutated local: {res:?}");
    }
}
