//! Rust-only repair: normalize inconsistent call arities across sibling calls to the same callee,
//! optionally dropping a synthetic `unused_parameter` from the function signature at the same time.
//!
//! When a saved candidate has accumulated search artifacts such as a synthetic `unused_parameter`,
//! a stray leading function parameter prepended to one call (`f(arg0, a, b, 1)`), and a missing
//! trailing constant on another call to the same callee (`f(x, y)` beside `f(z, w, 1)`), fixing
//! only one piece at a time (e.g. dropping `unused_parameter` alone) leaves the broken calls in
//! place and stalls greedy search.
//!
//! For each callee called multiple times with differing arities in the function body, this module
//! picks each candidate canonical arity `n >= 2` present among those calls and:
//! - for `(n + 1)`-arg calls whose first argument is a function parameter, drops that leading
//!   argument;
//! - for `(n - 1)`-arg calls, when all `n`-arg calls agree on a simple trailing argument `T`
//!   (literal, identifier, or `&identifier`), appends `, T`.
//!
//! It emits the normalized-calls child, and when the function signature also has an unused
//! `unused_parameter*` parameter, emits a combined child that drops it at the same time.
//!
//! Measured on N64 `ido-7.1 -O2 -mips2 -G 0` (`aero-fighters-assaul/func_80204C90`, 95 insns):
//! saved best 135 -> 0 in a single combined child.

use std::collections::{BTreeMap, BTreeSet};

use super::callee_arity_trim::arguments;
use super::csource::strip;
use super::escape;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, slice, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sibling_call_arity_normalize",
    families: &["sibling_call_arity_normalize"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "sibling_call_arity_normalize";
const UNUSED: &str = "unused_parameter";
const IDENT: &str = r"[A-Za-z_]\w*";
const MAX_CHILDREN: usize = 8;

type Text = Vec<char>;

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn mentions(body: &[char], name: &str) -> bool {
    !finditer(&re(&format!(r"(?<![\w.])(?<!->){name}\b")), body, 0, body.len()).is_empty()
}

fn is_simple_trailing_arg(arg: &str) -> bool {
    let trimmed = arg.trim();
    if trimmed.is_empty() || trimmed.len() > 32 {
        return false;
    }
    let chars: Text = trimmed.chars().collect();
    re(r"^(?:-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*|&?[A-Za-z_]\w*)$")
        .search(&chars, 0)
        .is_some()
}

struct CallSite {
    inner_start: usize,
    close: usize,
    args: Vec<(usize, usize)>,
}

fn find_calls(clean: &[char], opening: usize, end: usize) -> BTreeMap<String, Vec<CallSite>> {
    let mut by_callee: BTreeMap<String, Vec<CallSite>> = BTreeMap::new();
    let call_re = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    for hit in finditer(&call_re, clean, opening, end) {
        let callee = text(group(clean, &hit, 1));
        if matches!(
            callee.as_str(),
            "if" | "while" | "for" | "switch" | "return" | "sizeof" | "do"
        ) {
            continue;
        }
        let inner_start = hit[1].unwrap();
        let mut depth = 0i64;
        let mut close = None;
        for idx in (inner_start - 1)..end {
            if clean[idx] == '(' {
                depth += 1;
            } else if clean[idx] == ')' {
                depth -= 1;
                if depth == 0 {
                    close = Some(idx);
                    break;
                }
            }
        }
        let Some(close) = close else { continue };
        let inner = slice(clean, inner_start, close);
        let args = arguments(inner);
        by_callee.entry(callee).or_default().push(CallSite {
            inner_start,
            close,
            args,
        });
    }
    by_callee
}

fn non_overlapping(edits: &[Edit]) -> bool {
    let mut spans: Vec<(usize, usize)> = edits.iter().map(|&(a, b, _)| (a, b)).collect();
    spans.sort();
    for pair in spans.windows(2) {
        if pair[0].1 > pair[1].0 {
            return false;
        }
    }
    true
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let n: String = escape(name).iter().collect();
    let Some(found) = finditer(&re(&format!(r"\b{n}\s*\(")), &part.clean, 0, part.opening).pop() else {
        return vec![];
    };
    let param_start = found[1].unwrap();
    let Some(close_rel) = slice(&part.clean, param_start, part.opening)
        .iter()
        .rposition(|&c| c == ')')
    else {
        return vec![];
    };
    let param_end = param_start + close_rel;
    let list = text(slice(&part.clean, param_start, param_end));
    let body = slice(&part.clean, part.opening, part.end);

    // Parse parameter declarations if simple.
    let mut param_names: BTreeSet<String> = BTreeSet::new();
    let mut drop_unused_edit: Option<Edit> = None;
    if !list.contains('(') && !list.contains('[') && !list.contains("...") && list.is_ascii() {
        let declaration = re(r"^\s*(.*?[\s*])([A-Za-z_]\w*)\s*$");
        let mut parameters: Vec<(String, String)> = vec![];
        let mut all_parsed = true;
        for written in list.split(',') {
            let trimmed = written.trim();
            if trimmed.is_empty() || trimmed == "void" {
                all_parsed = false;
                break;
            }
            let chars: Text = written.chars().collect();
            let Some(m) = declaration.search(&chars, 0) else {
                all_parsed = false;
                break;
            };
            let pname = text(&chars[m[4].unwrap()..m[5].unwrap()]);
            param_names.insert(pname.clone());
            parameters.push((trimmed.to_string(), pname));
        }
        if all_parsed && !parameters.is_empty() {
            let unused: Vec<usize> = (0..parameters.len())
                .filter(|&i| parameters[i].1.starts_with(UNUSED) && !mentions(body, &parameters[i].1))
                .collect();
            if !unused.is_empty() && unused.len() < parameters.len() {
                let kept: Vec<&str> = parameters
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !unused.contains(i))
                    .map(|(_, p)| p.0.as_str())
                    .collect();
                drop_unused_edit = Some((param_start, param_end, cs(&kept.join(", "))));
            }
        }
    }

    let calls_by_callee = find_calls(&part.clean, part.opening, part.end);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: BTreeSet<String> = BTreeSet::new();

    for (_callee, calls) in &calls_by_callee {
        if calls.len() < 2 {
            continue;
        }
        let arities: BTreeSet<usize> = calls.iter().map(|c| c.args.len()).collect();
        if arities.len() < 2 {
            continue;
        }
        for &target_arity in &arities {
            if target_arity < 2 {
                continue;
            }
            // Check if all target_arity calls share the same simple trailing argument.
            let mut trailing_set: BTreeSet<String> = BTreeSet::new();
            for call in calls.iter().filter(|c| c.args.len() == target_arity) {
                let (a, b) = call.args[target_arity - 1];
                let arg_str = text(strip(slice(source, call.inner_start + a, call.inner_start + b)));
                trailing_set.insert(arg_str);
            }
            let canonical_trailing = if trailing_set.len() == 1 {
                let only = trailing_set.into_iter().next().unwrap();
                if is_simple_trailing_arg(&only) {
                    Some(only)
                } else {
                    None
                }
            } else {
                None
            };

            let mut call_edits: Vec<Edit> = vec![];
            for call in calls {
                if call.args.len() == target_arity + 1 {
                    let (a0, b0) = call.args[0];
                    let first_arg = text(strip(slice(source, call.inner_start + a0, call.inner_start + b0)));
                    if param_names.contains(&first_arg) {
                        let (a1, _) = call.args[1];
                        // Skip leading whitespace before the second argument so the call stays clean.
                        let mut next_start = call.inner_start + a1;
                        while next_start < call.close && source[next_start].is_whitespace() {
                            next_start += 1;
                        }
                        call_edits.push((call.inner_start + a0, next_start, vec![]));
                    }
                } else if call.args.len() + 1 == target_arity {
                    if let Some(ref trailing) = canonical_trailing {
                        call_edits.push((call.close, call.close, cs(&format!(", {trailing}"))));
                    }
                }
            }

            if call_edits.is_empty() || !non_overlapping(&call_edits) {
                continue;
            }

            let cand = edit(source, &call_edits);
            let cand_str = text(&cand);
            if seen.insert(cand_str) {
                out.push((cs(FAMILY), cand));
                if out.len() >= MAX_CHILDREN {
                    return out;
                }
            }

            if let Some(ref drop_edit) = drop_unused_edit {
                let mut combined = call_edits.clone();
                combined.push(drop_edit.clone());
                if non_overlapping(&combined) {
                    let cand2 = edit(source, &combined);
                    let cand2_str = text(&cand2);
                    if seen.insert(cand2_str) {
                        out.push((cs(FAMILY), cand2));
                        if out.len() >= MAX_CHILDREN {
                            return out;
                        }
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
        "sibling_call_arity_normalize.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str, name: &str) -> Vec<String> {
        variants(&cs(source), &cs(name))
            .iter()
            .map(|(_, t)| text(t))
            .collect()
    }

    #[test]
    fn normalizes_stray_leading_param_missing_trailing_arg_and_unused_param() {
        let src = "\
void f(s32 arg0, f32 unused_parameter) {
    void *msg = NULL;
    osRecvMesg(arg0, qSync, &msg, 1);
    osRecvMesg(qCmd, &msg);
    osRecvMesg(qAudio, &msg, 1);
}
";
        let got = children(src, "f");
        assert!(
            got.iter().any(|c| {
                c.contains("void f(s32 arg0)")
                    && c.contains("osRecvMesg(qSync, &msg, 1);")
                    && c.contains("osRecvMesg(qCmd, &msg, 1);")
                    && c.contains("osRecvMesg(qAudio, &msg, 1);")
            }),
            "expected combined normalized child, got:\n{got:#?}"
        );
    }

    #[test]
    fn drops_stray_leading_param_without_unused_parameter() {
        let src = "\
void f(s32 arg0) {
    foo(arg0, a, b);
    foo(c, d);
}
";
        let got = children(src, "f");
        assert!(
            got.iter().any(|c| c.contains("foo(a, b);") && c.contains("foo(c, d);")),
            "expected leading param dropped, got:\n{got:#?}"
        );
    }

    #[test]
    fn appends_shared_trailing_constant_only() {
        let src = "\
void f(s32 x) {
    bar(x, 1);
    bar(x);
}
";
        let got = children(src, "f");
        assert!(
            got.iter().any(|c| c.contains("bar(x, 1);\n    bar(x, 1);")),
            "expected missing trailing 1 appended, got:\n{got:#?}"
        );
    }

    #[test]
    fn skips_consistent_arities_or_non_param_first_arg() {
        let consistent = "\
void f(s32 arg0) {
    bar(a, 1);
    bar(b, 1);
}
";
        assert!(children(consistent, "f").is_empty());

        let non_param = "\
void f(s32 arg0) {
    bar(other, a, get_flag());
    bar(b, 2);
}
";
        assert!(children(non_param, "f").is_empty());
    }
}
