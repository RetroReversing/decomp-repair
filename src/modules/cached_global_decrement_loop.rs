//! Rust-only repair: eliminate a local scalar variable that mirrors an `extern`
//! scalar global across loop bounds and a tail decrement-with-writeback loop.
//!
//! Under IDO 7.1 (`-O2`), caching a global count in a local (`if ((count = gHitCount) >= ...)`
//! with `count = gHitCount;` refreshes and a tail loop `v = arr[count - 1]; count = count - 1;
//! if (v != K) break; gHitCount = count;`) causes IDO to strength-reduce an array pointer
//! (`addiu $v1, $v1, -4`) instead of indexing off `gHitCount` and keeping `addiu $t8, $v0, -1;
//! move $v0, $t8; ... sw $t8, ($s3)` in the branch delay slot. Replacing the mirror local with
//! the global directly, rewriting the tail as `while (G != 0) { ... G--; }`, and inlining the
//! one-use loop-test temp into `if (expr != K) { break; }` closes 355 -> 0 in one step.

use super::integer_repair_support::{decl_regex, edit, view, IDENT, INTEGER};
use super::pattern_repairs::{close, close_paren, finditer, group, re, slice, Edit};
use super::{cs, escape, RustRepairMeta};
use std::collections::{HashMap, HashSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cached_global_decrement_loop",
    families: &["cached_global_decrement_loop"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cached_global_decrement_loop";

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

fn line_indent(source: &[char], pos: usize) -> String {
    let mut s = pos;
    while s > 0 && source[s - 1] != '\n' {
        s -= 1;
    }
    let mut e = s;
    while e < pos && (source[e] == ' ' || source[e] == '\t') {
        e += 1;
    }
    to_string(&source[s..e])
}

fn skip_ws(clean: &[char], mut i: usize, end: usize) -> usize {
    while i < end && clean[i].is_whitespace() {
        i += 1;
    }
    i
}

struct TailLoopMatch {
    /// Span of the entire `if (v != 0) { ... do { ... } while (v != 0); }` construct.
    span_start: usize,
    span_end: usize,
    /// Optional `tmp = expr;` before the decrement.
    temp_assign: Option<(String, String)>,
    /// The `if (cond) { break; }` condition text (with `v` not yet substituted).
    break_cond: String,
}

fn trim_slice(chars: &[char]) -> &[char] {
    let mut s = 0;
    while s < chars.len() && chars[s].is_whitespace() {
        s += 1;
    }
    let mut e = chars.len();
    while e > s && chars[e - 1].is_whitespace() {
        e -= 1;
    }
    &chars[s..e]
}

/// Find a guarded decrement-with-writeback loop of the form:
/// ```c
/// if (v != 0) {
///     [do { } while (0);]
///     do {
///         [tmp = expr;]
///         v = v - 1; // or v--; or v -= 1;
///         if (cond) { break; }
///         G = v;
///     } while (v != 0);
/// }
/// ```
fn find_tail_decrement_loop(
    source: &[char],
    clean: &[char],
    start: usize,
    end: usize,
    var: &str,
    glob: &str,
) -> Option<TailLoopMatch> {
    let v = to_string(&escape(&cs(var)));
    let g = to_string(&escape(&cs(glob)));
    let guard_re = re(&format!(r"\bif\s*\(\s*{v}\s*!=\s*0\s*\)"));
    let fence_re = re(r"(?:do\s*\{\s*\}\s*while\s*\(\s*0\s*\)\s*;|\{\s*\})");
    let do_re = re(r"do\s*\{");
    let tail_while_re = re(&format!(r"^while\s*\(\s*{v}\s*!=\s*0\s*\)\s*;$"));
    let dec_re = re(&format!(
        r"^(?:{v}\s*=\s*{v}\s*-\s*1|{v}\s*--|--\s*{v}|{v}\s*-=\s*1)$"
    ));
    let assign_re = re(&format!(r"^({IDENT})\s*=(?!=)\s*(.+)$"));
    let if_re = re(r"^if\s*\(");
    let break_block_re = re(r"^\{\s*break\s*;\s*\}");
    let break_stmt_re = re(r"^break\s*;");
    let writeback_re = re(&format!(r"^{g}\s*=\s*{v}\s*;$"));

    for gm in finditer(&guard_re, clean, start, end) {
        let span_start = gm[0].unwrap();
        let after_cond = gm[1].unwrap();
        let outer_open = skip_ws(clean, after_cond, end);
        if outer_open >= end || clean[outer_open] != '{' {
            continue;
        }
        let Some(outer_close) = close(clean, outer_open, '{', '}') else {
            continue;
        };
        let outer_body_end = outer_close.saturating_sub(1);

        // Inside `if (v != 0) { ... }`, allow an optional `do { } while (0);` or `{ }` fence
        // followed by `do { <body> } while (v != 0);`.
        let mut p = skip_ws(clean, outer_open + 1, outer_body_end);
        if let Some(fm) = fence_re.match_at(clean, p) {
            p = skip_ws(clean, fm[1].unwrap(), outer_body_end);
        }

        let Some(dm) = do_re.match_at(clean, p) else {
            continue;
        };
        let do_open = dm[1].unwrap() - 1;
        let Some(do_close) = close(clean, do_open, '{', '}') else {
            continue;
        };
        let do_body_end = do_close.saturating_sub(1);

        let after_do = trim_slice(slice(clean, do_close, outer_body_end));
        if tail_while_re.match_at(after_do, 0).is_none() {
            continue;
        }

        // Parse the body of `do { ... }` step by step.
        let mut bp = skip_ws(clean, do_open + 1, do_body_end);
        let semi1 = match clean[bp..do_body_end].iter().position(|&c| c == ';') {
            Some(off) => bp + off,
            None => continue,
        };
        let stmt1_clean = trim_slice(slice(clean, bp, semi1));
        let stmt1_src = trim_slice(slice(source, bp, semi1));

        let temp_assign;
        if dec_re.match_at(stmt1_clean, 0).is_some() {
            temp_assign = None;
            bp = skip_ws(clean, semi1 + 1, do_body_end);
        } else {
            let Some(am) = assign_re.match_at(stmt1_clean, 0) else {
                continue;
            };
            let tname = to_string(group(stmt1_src, &am, 1)).trim().to_string();
            let texpr = to_string(group(stmt1_src, &am, 2)).trim().to_string();
            temp_assign = Some((tname, texpr));
            bp = skip_ws(clean, semi1 + 1, do_body_end);

            let semi2 = match clean[bp..do_body_end].iter().position(|&c| c == ';') {
                Some(off) => bp + off,
                None => continue,
            };
            let stmt2_clean = trim_slice(slice(clean, bp, semi2));
            if dec_re.match_at(stmt2_clean, 0).is_none() {
                continue;
            }
            bp = skip_ws(clean, semi2 + 1, do_body_end);
        }

        // Next statement must be `if (cond) { break; }` or `if (cond) break;`.
        let rem_clean = slice(clean, bp, do_body_end);
        let Some(im) = if_re.match_at(rem_clean, 0) else {
            continue;
        };
        let lparen = bp + im[1].unwrap() - 1;
        let Some(rparen) = close_paren(clean, lparen) else {
            continue;
        };
        if rparen > do_body_end {
            continue;
        }
        let break_cond = to_string(trim_slice(slice(source, lparen + 1, rparen.saturating_sub(1))));
        bp = skip_ws(clean, rparen, do_body_end);

        let after_if = slice(clean, bp, do_body_end);
        let break_len = if let Some(bm) = break_block_re.match_at(after_if, 0) {
            bm[1].unwrap()
        } else if let Some(bm) = break_stmt_re.match_at(after_if, 0) {
            bm[1].unwrap()
        } else {
            continue;
        };
        bp = skip_ws(clean, bp + break_len, do_body_end);

        // Final statement must be `G = v;`.
        let tail_stmt = trim_slice(slice(clean, bp, do_body_end));
        if writeback_re.match_at(tail_stmt, 0).is_none() {
            continue;
        }

        return Some(TailLoopMatch {
            span_start,
            span_end: outer_close,
            temp_assign,
            break_cond,
        });
    }
    None
}

fn replace_word_in_str(text: &str, from: &str, to: &str) -> String {
    let chars = cs(text);
    let occ = find_word_occurrences(&chars, 0, chars.len(), from);
    if occ.is_empty() {
        return text.to_string();
    }
    let edits: Vec<Edit> = occ.into_iter().map(|(s, e)| (s, e, cs(to))).collect();
    to_string(&edit(&chars, &edits))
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

    // Collect extern scalar integer globals declared before the function.
    let ext_re = re(&format!(
        r"\bextern\s+(?:const\s+|volatile\s+)?({INTEGER})\s+({IDENT})\s*;"
    ));
    let mut extern_globals: HashMap<String, String> = HashMap::new();
    for m in finditer(&ext_re, clean, 0, part.opening) {
        let ty = to_string(group(clean, &m, 1));
        let g = to_string(group(clean, &m, 2));
        extern_globals.insert(g, ty);
    }
    if extern_globals.is_empty() {
        return vec![];
    }

    // Collect integer locals declared in the function body.
    let d_re = decl_regex();
    let mut locals: Vec<(String, usize, usize)> = vec![];
    for m in finditer(&d_re, clean, part.opening, part.end) {
        let v = to_string(group(clean, &m, 2));
        let ds = m[0].unwrap();
        let de = m[1].unwrap();
        if locals.iter().any(|(n, _, _)| n == &v) {
            continue;
        }
        let addr_re = re(&format!(r"(?<![\w.>])&\s*{}\b", to_string(&escape(&cs(&v)))));
        if addr_re.search(slice(clean, part.opening, part.end), 0).is_some() {
            continue;
        }
        locals.push((v, ds, de));
    }

    for (var, decl_s, decl_e) in &locals {
        let v = to_string(&escape(&cs(var)));
        // Find all assignments to `var` outside the tail loop:
        // standalone `var = G;` or embedded `(var = G)`
        let embedded_re = re(&format!(r"\(\s*{v}\s*=(?!=)\s*({IDENT})\s*\)"));
        let standalone_re = re(&format!(r"(?<![\w.>]){v}\s*=(?!=)\s*({IDENT})\s*;"));

        let mut candidate_globals: HashSet<String> = HashSet::new();
        for m in finditer(&embedded_re, clean, part.opening, part.end) {
            let g = to_string(group(clean, &m, 1));
            if extern_globals.contains_key(&g) {
                candidate_globals.insert(g);
            }
        }
        for m in finditer(&standalone_re, clean, part.opening, part.end) {
            let g = to_string(group(clean, &m, 1));
            if extern_globals.contains_key(&g) {
                candidate_globals.insert(g);
            }
        }

        for glob in &candidate_globals {
            let Some(tail) =
                find_tail_decrement_loop(source, clean, part.opening, part.end, var, glob)
            else {
                continue;
            };

            // Verify there are no other writes to `var` outside `tail` other than `var = glob`.
            let any_write_re = re(&format!(
                r"(?<![\w.>])(?:{v}\s*(?:\+\+|--|[+\-*/%&|^]=|<<=|>>=|=(?!=))|(?:\+\+|--)\s*{v}\b)"
            ));
            let mut valid = true;
            let mut embedded_spans: Vec<(usize, usize)> = vec![];
            let mut standalone_spans: Vec<(usize, usize)> = vec![];

            for m in finditer(&embedded_re, clean, part.opening, part.end) {
                let s = m[0].unwrap();
                let e = m[1].unwrap();
                if s >= tail.span_start && e <= tail.span_end {
                    continue;
                }
                if to_string(group(clean, &m, 1)) == *glob {
                    embedded_spans.push((s, e));
                }
            }
            for m in finditer(&standalone_re, clean, part.opening, part.end) {
                let s = m[0].unwrap();
                let e = m[1].unwrap();
                if s >= tail.span_start && e <= tail.span_end {
                    continue;
                }
                if to_string(group(clean, &m, 1)) == *glob {
                    standalone_spans.push((s, e));
                }
            }

            for m in finditer(&any_write_re, clean, part.opening, part.end) {
                let s = m[0].unwrap();
                let e = m[1].unwrap();
                if s >= tail.span_start && e <= tail.span_end {
                    continue;
                }
                if s >= *decl_s && e <= *decl_e {
                    continue;
                }
                let in_emb = embedded_spans.iter().any(|&(es, ee)| s >= es && e <= ee);
                let in_std = standalone_spans.iter().any(|&(ss, se)| s >= ss && e <= se);
                if !in_emb && !in_std {
                    valid = false;
                    break;
                }
            }
            if !valid {
                continue;
            }

            // Build base edits outside the tail loop:
            // - remove `var` declaration
            // - replace `(var = glob)` with `glob`
            // - remove standalone `var = glob;`
            // - replace remaining reads of `var` with `glob`
            let mut base_edits: Vec<Edit> = vec![];
            let (lds, lde) = expand_line_span(source, *decl_s, *decl_e);
            base_edits.push((lds, lde, vec![]));

            for &(s, e) in &embedded_spans {
                base_edits.push((s, e, cs(glob)));
            }
            for &(s, e) in &standalone_spans {
                let (ls, le) = expand_line_span(source, s, e);
                base_edits.push((ls, le, vec![]));
            }
            for (s, e) in find_word_occurrences(clean, part.opening, part.end, var) {
                if (s >= *decl_s && e <= *decl_e)
                    || (s >= tail.span_start && e <= tail.span_end)
                    || embedded_spans.iter().any(|&(es, ee)| s >= es && e <= ee)
                    || standalone_spans.iter().any(|&(ss, se)| s >= ss && e <= se)
                {
                    continue;
                }
                base_edits.push((s, e, cs(glob)));
            }

            let ind = line_indent(source, tail.span_start);
            let cond_g = replace_word_in_str(&tail.break_cond, var, glob);

            // Check if `temp_assign` can be inlined into `cond_g`.
            let inlined_cond = tail.temp_assign.as_ref().and_then(|(tname, texpr)| {
                let texpr_g = replace_word_in_str(texpr, var, glob);
                let occ = find_word_occurrences(&cs(&cond_g), 0, cs(&cond_g).len(), tname);
                if occ.len() == 1 {
                    Some(replace_word_in_str(&cond_g, tname, &texpr_g))
                } else {
                    None
                }
            });

            // Variant 1: `while (G != 0) { if (inlined_cond) { break; } G--; }`
            if let Some(ref icond) = inlined_cond {
                let mut edits = base_edits.clone();
                let repl = format!(
                    "while ({glob} != 0) {{\n{ind}    if ({icond}) {{\n{ind}        break;\n{ind}    }}\n{ind}    {glob}--;\n{ind}}}"
                );
                edits.push((tail.span_start, tail.span_end, cs(&repl)));
                push(edit(source, &edits));
            }

            // Variant 2: `while (G != 0) { [tmp = expr(G);] if (cond_g) { break; } G--; }`
            {
                let mut edits = base_edits.clone();
                let tmp_line = match &tail.temp_assign {
                    Some((tname, texpr)) => {
                        let texpr_g = replace_word_in_str(texpr, var, glob);
                        format!("{ind}    {tname} = {texpr_g};\n")
                    }
                    None => String::new(),
                };
                let repl = format!(
                    "while ({glob} != 0) {{\n{tmp_line}{ind}    if ({cond_g}) {{\n{ind}        break;\n{ind}    }}\n{ind}    {glob}--;\n{ind}}}"
                );
                edits.push((tail.span_start, tail.span_end, cs(&repl)));
                push(edit(source, &edits));
            }

            // Variant 3: `if (G != 0) { do { if (inlined_cond) { break; } G--; } while (G != 0); }`
            if let Some(ref icond) = inlined_cond {
                let mut edits = base_edits.clone();
                let repl = format!(
                    "if ({glob} != 0) {{\n{ind}    do {{\n{ind}        if ({icond}) {{\n{ind}            break;\n{ind}        }}\n{ind}        {glob}--;\n{ind}    }} while ({glob} != 0);\n{ind}}}"
                );
                edits.push((tail.span_start, tail.span_end, cs(&repl)));
                push(edit(source, &edits));
            }
        }
    }

    // Keep `close_paren` imported only if needed; silence unused import if not used.
    let _ = close_paren;

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cached_global_decrement_loop.variants" => {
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
extern s32 gHitCount;
extern s32 *gHitIdArray;
extern f32 *gHitScoreArray;
extern f32 *gHitPosArray;
extern u16 gHitQueryCapacity;
extern char sUvDbSortHitsTooManyHitsMsg[];
void debugPrintf(char *);

void func_80209508(void) {
    s32 i;
    s32 j;
    s32 count;
    s32 idTmp;
    f32 keyI;
    f32 v0a;
    f32 v1a;
    f32 v2a;

    if ((count = gHitCount) >= gHitQueryCapacity) {
        debugPrintf(sUvDbSortHitsTooManyHitsMsg);
        return;
    }
    for (i = 0; i < count; i++) {
        for (j = i; j < count; j++) {
            if (gHitScoreArray[j] < gHitScoreArray[i]) {
                idTmp = gHitIdArray[i];
                count = gHitCount;
            }
        }
    }
    if (count != 0) {
        do { } while (0);
        do {
            v1a = gHitScoreArray[count - 1];
            count = count - 1;
            if (v1a != 2.0f) {
                break;
            }
            gHitCount = count;
        } while (count != 0);
    }
}
";

    #[test]
    fn eliminates_cached_global_and_rewrites_tail_decrement_loop() {
        let src = cs(SAMPLE);
        let part = view(&src, &cs("func_80209508")).expect("view failed");
        let tail = find_tail_decrement_loop(
            &src,
            &part.clean,
            part.opening,
            part.end,
            "count",
            "gHitCount",
        );
        assert!(tail.is_some(), "find_tail_decrement_loop returned None");
        let res = variants(&src, &cs("func_80209508"));
        let texts: Vec<String> = res.iter().map(|(_, t)| to_string(t)).collect();
        assert!(
            texts.iter().any(|t| {
                !t.contains("s32 count;")
                    && t.contains("if (gHitCount >= gHitQueryCapacity)")
                    && t.contains("for (i = 0; i < gHitCount; i++)")
                    && !t.contains("count = gHitCount;")
                    && t.contains("while (gHitCount != 0)")
                    && t.contains("if (gHitScoreArray[gHitCount - 1] != 2.0f)")
                    && t.contains("gHitCount--;")
            }),
            "expected inlined while-loop variant; got:\n{texts:#?}"
        );
    }

    #[test]
    fn skips_when_local_has_unrelated_mutation() {
        let src = cs(
            "extern s32 gCount;\nvoid f(void) {\n    s32 count;\n    count = gCount;\n    count += 2;\n    if (count != 0) {\n        do {\n            count = count - 1;\n            if (count == 1) { break; }\n            gCount = count;\n        } while (count != 0);\n    }\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty(), "should not fire when local is mutated outside tail loop: {res:?}");
    }
}
