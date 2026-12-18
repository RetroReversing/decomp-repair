//! Rust-only repair: merge two adjacent equal-depth `do { ... } while (0);` fences while dropping a stray trailing
//! parameter argument from a multi-argument call inside them (and its local prototype).
//!
//! ```text
//! f64 g(s32, void *);                                  f64 g(s32);
//! ...                                                  ...
//! do { do { do { *p = (f32) g(0, arg0); }              do { do { do { *p = (f32) g(0);
//!     while (0); } while (0); } while (0);      ->         h(arg0); } while (0); } while (0); } while (0);
//! do { do { do { h(arg0); } while (0); }
//!     while (0); } while (0);
//! ```
//!
//! On IDO 7.1 `-O2` (aero-fighters-assaul `func_80302A04`, 43 instructions, saved score 160), m2c passed a bogus
//! trailing `arg0` to `func_80207130(0, arg0)` and an earlier fence pass wrapped the store and the following
//! `func_80302BE8(arg0)` call in separate depth-3 `do/while(0)` fences. Dropping `arg0` alone stayed at 160 because
//! the fence boundary still re-spilled `$a0` to `0x18($sp)` in `jal func_80302BE8`'s delay slot; merging the two
//! fences alone regressed to 1645 because keeping `arg0` in the first call raised its loop-weighted ref count and
//! promoted it into `$s0`. Combining both edits in one child reached 0 (exact match).

use super::callee_arity_trim::arguments;
use super::csource::{blank, find, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "fenced_call_arg_drop_merge";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 66,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

struct Fence {
    depth: usize,
    start: usize,
    end: usize,
    inner_start: usize,
    inner_end: usize,
}

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn skip_ws(text: &[char], mut i: usize, end: usize) -> usize {
    let hi = end.min(text.len());
    while i < hi && text[i].is_whitespace() {
        i += 1;
    }
    i
}

/// Match a single `do { ... } while (0);` starting at `at` (ignoring leading whitespace).
/// Returns `(outer_start, outer_end, inner_start, inner_end)`.
fn match_one_fence(clean: &[char], at: usize, stop: usize) -> Option<(usize, usize, usize, usize)> {
    let start = skip_ws(clean, at, stop);
    let hit = re(r"do\s*\{").match_at(slice(clean, start, stop), 0)?;
    let opening = start + hit[1].unwrap() - 1;
    let shut = close(clean, opening, '{', '}').filter(|&s| s != 0 && s <= stop)?;
    let latch = re(r"\s*while\s*\(\s*0\s*\)\s*;").match_at(slice(clean, shut, stop), 0)?;
    let end = shut + latch[1].unwrap();
    let inner_start = skip_ws(clean, opening + 1, shut - 1);
    let inner_end = opening + 1 + rstrip(slice(clean, opening + 1, shut - 1)).len();
    Some((start, end, inner_start, inner_end))
}

/// Match a maximal chain of nested `do { ... } while (0);` wrappers starting at `at`.
fn match_fence_chain(clean: &[char], at: usize, stop: usize) -> Option<Fence> {
    let (start, end, mut inner_start, mut inner_end) = match_one_fence(clean, at, stop)?;
    let mut depth = 1usize;
    while let Some((_, sub_end, sub_in_start, sub_in_end)) = match_one_fence(clean, inner_start, inner_end) {
        if skip_ws(clean, sub_end, inner_end) != inner_end {
            break;
        }
        depth += 1;
        inner_start = sub_in_start;
        inner_end = sub_in_end;
    }
    Some(Fence { depth, start, end, inner_start, inner_end })
}

/// Extract parameter identifier names from the function's header in `clean[span.0..opening]`.
fn function_params(clean: &[char], fn_start: usize, opening: usize) -> Vec<Text> {
    let head = slice(clean, fn_start, opening);
    let Some(lparen) = head.iter().position(|&c| c == '(') else { return vec![] };
    let Some(rparen) = close_paren(head, lparen) else { return vec![] };
    let inner = slice(head, lparen + 1, rparen - 1);
    if strip(inner).is_empty() || strip(inner) == cs("void").as_slice() {
        return vec![];
    }
    let ident_re = re(&format!(r"\b({IDENT})\b"));
    let mut params = vec![];
    for (a, b) in arguments(inner) {
        let piece = strip(slice(inner, a, b));
        let before_bracket = piece.iter().position(|&c| c == '[').map_or(piece, |k| &piece[..k]);
        let mut last: Option<Text> = None;
        for hit in finditer(&ident_re, before_bracket, 0, before_bracket.len()) {
            last = Some(group(before_bracket, &hit, 1).to_vec());
        }
        if let Some(name) = last {
            if name != cs("void") {
                params.push(name);
            }
        }
    }
    params
}

/// Find all calls to `callee` in `clean[lo..hi]` and return `(arg_spans)` for each call.
fn callee_calls(clean: &[char], lo: usize, hi: usize, callee: &[char]) -> Vec<(usize, usize, Vec<(usize, usize)>)> {
    let pat = re(&format!(r"(?<![\w.>]){}\s*\(", e(callee)));
    let mut out = vec![];
    for hit in finditer(&pat, clean, lo, hi) {
        let lparen = hit[1].unwrap() - 1;
        let Some(rparen) = close_paren(clean, lparen) else { continue };
        let args = arguments(slice(clean, lparen + 1, rparen - 1))
            .into_iter()
            .map(|(a, b)| (lparen + 1 + a, lparen + 1 + b))
            .collect();
        out.push((lparen, rparen, args));
    }
    out
}

/// Trim the last parameter from every matching non-variadic local prototype of `callee` outside `fn_span`.
fn trim_prototype_edits(clean: &[char], fn_span: (usize, usize), callee: &[char], arity: usize) -> Vec<Edit> {
    let pat = re_m(&format!(r"^[^\n;{{}}#]*\b{}\s*\(([^()]*)\)\s*;", e(callee)));
    let mut edits = vec![];
    for hit in finditer(&pat, clean, 0, clean.len()) {
        let start = hit[0].unwrap();
        if fn_span.0 <= start && start < fn_span.1 {
            continue;
        }
        let params_start = hit[2].unwrap();
        let params_end = hit[3].unwrap();
        let params_slice = slice(clean, params_start, params_end);
        if super::pattern_repairs::contains(params_slice, "...") {
            continue;
        }
        let spans = arguments(params_slice);
        if spans.len() != arity || arity < 2 {
            continue;
        }
        let cut_from = params_start + spans[arity - 2].1;
        let cut_to = params_start + spans[arity - 1].1;
        edits.push((cut_from, cut_to, vec![]));
    }
    edits
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some((fn_start, _)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let params = function_params(&clean, fn_start, part.opening);
    if params.is_empty() {
        return vec![];
    }

    // Find all adjacent equal-depth `do { ... } while (0);` pairs in the function body.
    let mut pairs: Vec<(Fence, Fence)> = vec![];
    let mut seen_pair_starts: Vec<usize> = vec![];
    for hit in finditer(&re(r"\bdo\s*\{"), &clean, part.opening + 1, part.end) {
        let at = hit[0].unwrap();
        if seen_pair_starts.contains(&at) {
            continue;
        }
        let Some(first) = match_fence_chain(&clean, at, part.end) else { continue };
        let next_at = skip_ws(&clean, first.end, part.end);
        let Some(second) = match_fence_chain(&clean, next_at, part.end) else { continue };
        if first.depth == second.depth && first.inner_start < first.inner_end && second.inner_start < second.inner_end {
            seen_pair_starts.push(first.start);
            pairs.push((first, second));
        }
    }
    if pairs.is_empty() {
        return vec![];
    }

    let call_re = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let keywords = ["if", "while", "for", "switch", "return", "sizeof"];
    let mut out: Vec<Text> = vec![];

    for (first, second) in &pairs {
        // Collect candidate callees inside either fenced body whose last argument is a function parameter.
        let mut callees: Vec<(Text, usize)> = vec![];
        for &(lo, hi) in &[(first.inner_start, first.inner_end), (second.inner_start, second.inner_end)] {
            for hit in finditer(&call_re, &clean, lo, hi) {
                let callee = group(&clean, &hit, 1).to_vec();
                if keywords.iter().any(|k| callee == cs(k)) {
                    continue;
                }
                let lparen = hit[1].unwrap() - 1;
                let Some(rparen) = close_paren(&clean, lparen) else { continue };
                let args = arguments(slice(&clean, lparen + 1, rparen - 1));
                if args.len() < 2 {
                    continue;
                }
                let last = strip(slice(&clean, lparen + 1 + args[args.len() - 1].0, lparen + 1 + args[args.len() - 1].1));
                if params.iter().any(|p| p.as_slice() == last) {
                    let key = (callee, args.len());
                    if !callees.contains(&key) {
                        callees.push(key);
                    }
                }
            }
        }

        for (callee, arity) in callees {
            let all_calls = callee_calls(&clean, part.opening + 1, part.end, &callee);
            if all_calls.is_empty() || all_calls.iter().any(|(_, _, a)| a.len() != arity) {
                continue;
            }
            let mut edits: Vec<Edit> = vec![(first.inner_end, second.inner_start, cs(" "))];
            for (_, _, args) in &all_calls {
                edits.push((args[arity - 2].1, args[arity - 1].1, vec![]));
            }
            edits.extend(trim_prototype_edits(&clean, (fn_start, part.end), &callee, arity));
            let cand = edit(source, &edits);
            if cand.as_slice() != source && !out.contains(&cand) {
                out.push(cand);
                if out.len() >= LIMIT {
                    break;
                }
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }

    out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fenced_call_arg_drop_merge.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    const SRC: &str = r#"f64 func_80207130(s32, void *);                 /* extern */
s32 func_80302BE8(void *);                      /* extern */

void func_80302A04(void *arg0) {
    if (*(s32 *)((s8 *)arg0 + 0x2928) != (s32)(*(s32 **)((s8 *)arg0 + 0x2924))) {
        if (*(u8 *)((s8 *)(*(s32 **)((s8 *)arg0 + 0x2924)) + 0x14) == 0) {
            { void *__fence_temp_v0; do { do { __fence_temp_v0 = (*(s32 **)((s8 *)arg0 + 0x2924)); } while (0); } while (0); *(u8 *)((s8 *)__fence_temp_v0 + 0x14) = 1U; }
            do { do { do { (*(f32 *)((s8 *)(*(s32 **)((s8 *)arg0 + 0x2924)) + 0x18)) = (f32) func_80207130(0, arg0); } while (0); } while (0); } while (0);
            do { do { do { func_80302BE8(arg0); } while (0); } while (0); } while (0);
        }
        if ((f64) (*(f32 *)((s8 *)(*(s32 **)((s8 *)arg0 + 0x2924)) + 0xC)) < (func_80207130(0, arg0) - (f64) (*(f32 *)((s8 *)(*(s32 **)((s8 *)arg0 + 0x2924)) + 0x18)))) {
            (*(s8 *)((s8 *)(*(s32 **)((s8 *)arg0 + 0x2924)) + 0x14)) = 0;
        }
    }
}
"#;

    #[test]
    fn merges_equal_depth_fences_and_drops_trailing_param_arg() {
        let kids: Vec<String> = variants(&cs(SRC), &cs("func_80302A04")).into_iter().map(|(_, t)| s(&t)).collect();
        assert_eq!(kids.len(), 1, "{kids:#?}");
        let got = &kids[0];
        assert!(got.contains("f64 func_80207130(s32);"), "{got}");
        assert!(
            got.contains(
                "do { do { do { (*(f32 *)((s8 *)(*(s32 **)((s8 *)arg0 + 0x2924)) + 0x18)) = (f32) func_80207130(0); func_80302BE8(arg0); } while (0); } while (0); } while (0);"
            ),
            "{got}"
        );
        assert!(got.contains("< (func_80207130(0) -"), "{got}");
        assert!(!got.contains("func_80207130(0, arg0)"), "{got}");
    }

    #[test]
    fn skips_mismatched_fence_depths_or_non_param_args() {
        let diff_depth = SRC.replace(
            "do { do { do { func_80302BE8(arg0); } while (0); } while (0); } while (0);",
            "do { do { func_80302BE8(arg0); } while (0); } while (0);",
        );
        assert!(variants(&cs(&diff_depth), &cs("func_80302A04")).is_empty());

        let non_param = SRC.replace("func_80207130(0, arg0)", "func_80207130(0, 1)");
        assert!(variants(&cs(&non_param), &cs("func_80302A04")).is_empty());
    }
}
