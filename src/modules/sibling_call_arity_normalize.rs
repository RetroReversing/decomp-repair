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
//! A call with more arguments than its shortest sibling is also cut to the sibling's count: m2c passes what the argument
//! registers still held, behind the real ones (`dist(x, 0.0f, p, q)` beside `dist(z)`) or, one too many, in front of a
//! float the callee takes in an integer register (`hit(a, b, c, arg3, r, &t)` beside `hit(a, b, c, r, &t)`, where the
//! target has `mfc1 $a3`: `arg3` is only the caller's own `$a3`). There the argument the caller itself got in that
//! register goes, and when the target moves a float into it, the parameter passed in its place is an `f32` and the
//! callee's empty prototype gets its types, all in one child. Cases: an f64 ball step (SN GCC 2.8.1), 685 -> 150; a
//! segment test (KMC GCC 2.7.2), 1620 -> 515.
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
    needs: &["source", "name", "asm"],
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

/// The type a name is declared with, by a parameter list or a declaration of its own.
fn declared(clean: &[char], from: usize, to: usize, name: &str) -> Option<String> {
    let n: String = escape(&cs(name)).iter().collect();
    let hit = re(&format!(r"(?<=[;{{}}(,\n])\s*((?:const\s+|volatile\s+)?(?:struct\s+)?[A-Za-z_]\w*[\s*]*?)\s*(?<![\w]){n}\s*(?=[;,)\[=])"));
    let m = finditer(&hit, clean, from, to).into_iter().next()?;
    let t = text(strip(group(clean, &m, 1)));
    (!matches!(t.as_str(), "return" | "goto" | "else" | "case")).then_some(t)
}

/// The calls longer than their shortest sibling, cut to its count.
fn cut(source: &[char], part: &super::integer_repair_support::View, params: &[(String, usize, usize)], callee: &str, calls: &[CallSite], asm: &str) -> Vec<Text> {
    let least = calls.iter().map(|c| c.args.len()).min().unwrap_or(0);
    if least == 0 {
        return vec![];
    }
    let mut out = vec![];
    let mut tails: Vec<Edit> = vec![];
    for call in calls.iter().filter(|c| c.args.len() > least) {
        tails.push((call.inner_start + call.args[least - 1].1, call.close, vec![]));
    }
    out.push(edit(source, &tails));
    let arg = |c: &CallSite, k: usize| text(strip(slice(source, c.inner_start + c.args[k].0, c.inner_start + c.args[k].1)));
    for call in calls.iter().filter(|c| c.args.len() == least + 1) {
        for k in 0..call.args.len().min(4).min(params.len()) {
            if k + 1 >= call.args.len() || arg(call, k) != params[k].0 {
                continue;
            }
            // it stands in its place in the sibling too: then it is no leftover
            if calls.iter().any(|c| c.args.len() == least && arg(c, k) == params[k].0) {
                continue;
            }
            let mut start = call.inner_start + call.args[k + 1].0;
            while start < call.close && source[start].is_whitespace() {
                start += 1;
            }
            let drop = (call.inner_start + call.args[k].0, start, vec![' ']);
            let next = arg(call, k + 1);
            // a float moved to that register for one of the calls
            let lines: Vec<&str> = asm.lines().collect();
            let floated = lines.iter().enumerate().any(|(n, l)| l.contains("jal") && l.contains(callee) && lines[n.saturating_sub(12)..(n + 2).min(lines.len())].iter().any(|l| l.contains("mfc1") && l.contains(&format!("$a{k},"))));
            let typed = params.iter().find(|p| p.0 == next).filter(|_| floated).and_then(|p| {
                let mut types = vec![];
                for at in (0..call.args.len()).filter(|at| *at != k) {
                    let a = arg(call, at);
                    types.push(if at == k + 1 {
                        "f32".to_string()
                    } else if let Some(n) = a.strip_prefix('&') {
                        format!("{} *", declared(&part.clean, params[0].1.saturating_sub(2), part.end, n.trim())?)
                    } else {
                        declared(&part.clean, params[0].1.saturating_sub(2), part.end, &a)?
                    });
                }
                let n: String = escape(&cs(callee)).iter().collect();
                let empty = finditer(&re(&format!(r"(?<![\w.>]){n}\s*(\(\s*\))\s*;")), &part.clean, 0, part.opening);
                let [m] = &empty[..] else { return None };
                Some(vec![(m[2].unwrap(), m[3].unwrap(), cs(&format!("({})", types.join(", ")))), (p.1, p.2, cs(&format!("f32 {next}")))])
            });
            if let Some(typed) = typed {
                out.push(edit(source, &[typed, vec![drop.clone()]].concat()));
            }
            out.push(edit(source, &[drop]));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    variants_with(source, name, &[])
}

pub fn variants_with(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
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
    let mut places: Vec<(String, usize, usize)> = vec![];
    if !list.contains('(') && !list.contains('[') && !list.contains("...") && list.is_ascii() {
        let declaration = re(r"^\s*(.*?[\s*])([A-Za-z_]\w*)\s*$");
        let mut parameters: Vec<(String, String)> = vec![];
        let mut all_parsed = true;
        let mut at = 0;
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
            let lead = written.chars().take_while(|c| c.is_whitespace()).count();
            let from = param_start + at;
            places.push((pname.clone(), from + lead, from + written.trim_end().chars().count()));
            at += written.chars().count() + 1;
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

    for (callee, calls) in &calls_by_callee {
        if calls.len() < 2 {
            continue;
        }
        let arities: BTreeSet<usize> = calls.iter().map(|c| c.args.len()).collect();
        if arities.len() < 2 {
            continue;
        }
        for child in cut(source, &part, &places, callee, calls, &text(asm)) {
            if seen.insert(text(&child)) {
                out.push((cs(FAMILY), child));
                if out.len() >= MAX_CHILDREN {
                    return out;
                }
            }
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
            let (source, name, asm) = (super::fmt::text(a[0]), super::fmt::text(a[1]), super::fmt::text(a.get(2).copied().unwrap_or("")));
            let mut v = variants_with(&source, &name, &asm);
            v.retain(|(_, child)| super::call_slots::keeps(&source, child, &name, &asm));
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
    fn a_longer_call_is_cut_to_its_sibling() {
        let src = "f64 dist();\nvoid f(s32 arg0) {\n    f64 a;\n    f64 b;\n    a = dist(x, 0.0f, (void *) &T[arg0], q);\n    b = dist(z);\n}\n";
        assert!(children(src, "f").iter().any(|c| c.contains("a = dist(x);") && c.contains("b = dist(z);")), "{:#?}", children(src, "f"));
    }

    #[test]
    fn the_callers_own_register_goes_from_the_middle_with_the_types() {
        let src = "s32 hit ( ) ;\ns32 f(f32 * arg0, f32 * arg1, void * arg2, f32 * arg3, void * arg4) {\n    f32 t;\n    s32 n;\n    n = hit(arg0, arg1, arg2, arg3, arg4, &t);\n    n += hit(arg0, arg1, arg2, 1.0f, &t);\n    return n;\n}\n";
        let asm = cs("lwc1 $f20, 0x40($sp)\nmfc1 $a3, $f20\njal hit\nmove $a2, $s1\n");
        let got: Vec<String> = variants_with(&cs(src), &cs("f"), &asm).iter().map(|(_, t)| text(t)).collect();
        assert!(got.iter().any(|c| c.contains("hit (f32 *, f32 *, void *, f32, f32 *) ;") && c.contains("f32 * arg3, f32 arg4)") && c.contains("n = hit(arg0, arg1, arg2, arg4, &t);")), "{got:#?}");
        assert!(variants(&cs(src), &cs("f")).iter().all(|(_, t)| !text(t).contains("f32 arg4")));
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
        // its leading argument stays: only the cut to the sibling's count is offered
        let got = children(non_param, "f");
        assert!(got.len() == 1 && got[0].contains("bar(other, a);"), "{got:#?}");
    }
}
