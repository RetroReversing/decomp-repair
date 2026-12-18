//! Capture an `f32` return value from a `void`-declared callee when the
//! immediately following call passes `0.0f` or `unset_f0` in an argument slot.
//!
//! When a callee (such as a matched C++ vtable thunk) was matched as `void`
//! even though it returns a float in `$f0`, m2c drops the return value and
//! passes `0.0f` (or `unset_f0`) to the next call, which under IDO/MIPS O32
//! compiles to `move $a1, $zero` instead of `mfc1 $a1, $f0`.
//!
//! This repair retypes the first callee's prototype from `void` to `f32`,
//! retypes the second callee's placeholder parameter (e.g. `M2C_UNK`/`s32`)
//! to `f32` when present, and either captures the return value into an
//! existing `f32`/`float` local or nests the call directly as the argument.

use std::collections::{HashMap, HashSet};

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "void_call_float_arg_capture",
    families: &["void_call_float_arg_capture"],
    needs: &["source", "name"],
    order: 156,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "void_call_float_arg_capture";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn split_top_level(s: &str) -> Vec<(usize, usize)> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push((start, idx));
                start = idx + 1;
            }
            _ => {}
        }
    }
    if start <= s.len() && !s[start..].trim().is_empty() {
        parts.push((start, s.len()));
    }
    parts
}

fn is_placeholder_float_arg(arg: &str) -> bool {
    let t = arg.trim();
    t == "0.0f" || t == "0.0" || t == "unset_f0" || t.starts_with("unset_f")
}

fn retype_param_to_f32(param: &str) -> Option<String> {
    let trimmed = param.trim();
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }
    let placeholder = matches!(tokens[0], "M2C_UNK" | "M2C_UNK32" | "s32" | "u32" | "int");
    if !placeholder || trimmed.contains('*') {
        return None;
    }
    let leading_ws_len = param.len() - param.trim_start().len();
    let leading_ws = &param[..leading_ws_len];
    if tokens.len() == 1 {
        Some(format!("{leading_ws}f32"))
    } else {
        Some(format!("{leading_ws}f32 {}", tokens[1..].join(" ")))
    }
}

fn local_priority(name: &str) -> usize {
    if name == "temp_fv0" {
        0
    } else if name.starts_with("temp_f") {
        1
    } else if name.starts_with("var_f") {
        2
    } else if name.starts_with("unset_f") {
        3
    } else {
        4
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    // Collect `void callee(...);` prototypes before the function body.
    let void_proto_re = re(r"\b(extern\s+)?void\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(([^)]*)\)\s*;");
    let mut void_protos: HashMap<String, (usize, usize, String, String)> = HashMap::new();
    for pm in finditer(&void_proto_re, clean, 0, part.opening) {
        let ext = pm[2]
            .and_then(|s| pm[3].map(|e| to_string(&clean[s..e])))
            .unwrap_or_default();
        let callee = to_string(group(clean, &pm, 2));
        let params = to_string(group(clean, &pm, 3));
        void_protos
            .entry(callee)
            .or_insert((pm[0].unwrap(), pm[1].unwrap(), ext, params));
    }
    if void_protos.is_empty() {
        return vec![];
    }

    // Collect all function prototypes before the function body so we can retype
    // the second callee's placeholder parameter if needed.
    let any_proto_re = re_m(
        r"^[ \t]*((?:extern\s+)?[A-Za-z_][A-Za-z0-9_\s\*]*?)\b([A-Za-z_][A-Za-z0-9_]*)\s*\(([^)]*)\)\s*;",
    );
    let mut all_protos: HashMap<String, (usize, usize, String, String)> = HashMap::new();
    for pm in finditer(&any_proto_re, clean, 0, part.opening) {
        let ret_prefix = to_string(group(clean, &pm, 1));
        let callee = to_string(group(clean, &pm, 2));
        let params = to_string(group(clean, &pm, 3));
        if ret_prefix.contains("typedef") {
            continue;
        }
        all_protos
            .entry(callee)
            .or_insert((pm[0].unwrap(), pm[1].unwrap(), ret_prefix, params));
    }

    // Collect existing scalar f32/float locals in the function body.
    let float_local_re = re_m(r"^[ \t]*(?:f32|float)[ \t]+([A-Za-z_][A-Za-z0-9_]*)[ \t]*;");
    let mut float_locals: Vec<String> = Vec::new();
    let mut seen_locals: HashSet<String> = HashSet::new();
    for lm in finditer(&float_local_re, clean, part.opening, part.end) {
        let var = to_string(group(clean, &lm, 1));
        if seen_locals.insert(var.clone()) {
            float_locals.push(var);
        }
    }
    float_locals.sort_by_key(|v| local_priority(v));
    float_locals.truncate(4);

    // Collect every standalone/assigned call statement in the function body so
    // consecutive calls in runs of 3+ (e.g. A(); B(); C(0.0f);) are all checked.
    let call_stmt_re = re_m(
        r"^([ \t]*)((?:[A-Za-z_][A-Za-z0-9_]*[ \t]*=[ \t]*)?)([A-Za-z_][A-Za-z0-9_]*)\(([^;\n]*)\);[ \t]*$",
    );
    struct CallStmt {
        start: usize,
        end: usize,
        indent: String,
        lhs: String,
        callee: String,
        args: String,
    }
    let mut calls = Vec::new();
    for m in finditer(&call_stmt_re, clean, part.opening, part.end) {
        calls.push(CallStmt {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            indent: to_string(group(clean, &m, 1)),
            lhs: to_string(group(clean, &m, 2)),
            callee: to_string(group(clean, &m, 3)),
            args: to_string(group(clean, &m, 4)),
        });
    }

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for pair in calls.windows(2) {
        let first = &pair[0];
        let second = &pair[1];
        if !first.lhs.is_empty() {
            continue;
        }
        // Must be immediately adjacent statements (only whitespace/newlines between them).
        let between = &clean[first.end..second.start];
        if !between.iter().all(|c| c.is_whitespace()) {
            continue;
        }
        let indent1 = &first.indent;
        let c1 = &first.callee;
        let args1 = &first.args;
        let indent2 = &second.indent;
        let lhs2 = &second.lhs;
        let c2 = &second.callee;
        let args2 = &second.args;

        if c1 == c2 {
            continue;
        }
        let Some(&(p1_s, p1_e, ref p1_ext, ref p1_params)) = void_protos.get(c1) else {
            continue;
        };

        let arg_spans = split_top_level(args2);
        let pair_start = first.start;
        let pair_end = second.end;

        for (arg_idx, &(a_s, a_e)) in arg_spans.iter().enumerate() {
            let arg_text = &args2[a_s..a_e];
            if !is_placeholder_float_arg(arg_text) {
                continue;
            }
            let lead_ws_len = arg_text.len() - arg_text.trim_start().len();
            let lead_ws = &arg_text[..lead_ws_len];

            // Build prototype edits (retype c1 -> f32, and c2's arg_idx param -> f32 if placeholder).
            let mut proto_edits: Vec<(usize, usize, Vec<char>)> = vec![(
                p1_s,
                p1_e,
                cs(&format!("{p1_ext}f32 {c1}({p1_params});")),
            )];

            if let Some(&(p2_s, p2_e, ref p2_ret, ref p2_params)) = all_protos.get(c2) {
                let param_spans = split_top_level(p2_params);
                if let Some(&(ps, pe)) = param_spans.get(arg_idx) {
                    if let Some(new_param) = retype_param_to_f32(&p2_params[ps..pe]) {
                        let new_p2_params =
                            format!("{}{}{}", &p2_params[..ps], new_param, &p2_params[pe..]);
                        let line_indent_start = p2_s;
                        let orig_line = to_string(&source[p2_s..p2_e]);
                        let orig_indent_len = orig_line.len() - orig_line.trim_start().len();
                        let orig_indent = &orig_line[..orig_indent_len];
                        proto_edits.push((
                            line_indent_start,
                            p2_e,
                            cs(&format!("{orig_indent}{p2_ret}{c2}({new_p2_params});")),
                        ));
                    }
                }
            }

            // Variant A: capture c1's return into an existing scalar f32/float local.
            for loc in &float_locals {
                let new_args2 = format!("{}{lead_ws}{loc}{}", &args2[..a_s], &args2[a_e..]);
                let replacement = format!(
                    "{indent1}{loc} = {c1}({args1});\n{indent2}{lhs2}{c2}({new_args2});"
                );
                let mut edits = proto_edits.clone();
                edits.push((pair_start, pair_end, cs(&replacement)));
                edits.sort_by_key(|(s, _, _)| *s);
                push(edit(source, &edits));
            }

            // Variant B: nest c1(...) directly as the argument to c2(...).
            let nested_args2 =
                format!("{}{lead_ws}{c1}({args1}){}", &args2[..a_s], &args2[a_e..]);
            let nested_replacement = format!("{indent2}{lhs2}{c2}({nested_args2});");
            let mut edits = proto_edits;
            edits.push((pair_start, pair_end, cs(&nested_replacement)));
            edits.sort_by_key(|(s, _, _)| *s);
            push(edit(source, &edits));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_call_float_arg_capture.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_void_call_float_return_into_local_and_retypes_prototypes() {
        let src = cs(
            "void math_mtx4Identity(float *);\n\
             void func_8031823C(void *);\n\
             M2C_UNK func_802D0154(f32 *, M2C_UNK, M2C_UNK);\n\
             s32 func_8029DBB0(void *sp80) {\n\
                 f32 sp40[12];\n\
                 f32 temp_fv0;\n\
                 math_mtx4Identity(&sp40);\n\
                 func_8031823C(sp80);\n\
                 func_802D0154(&sp40, 0.0f, 0x7A);\n\
                 return 1;\n\
             }\n",
        );
        let res = variants(&src, &cs("func_8029DBB0"));
        assert!(
            res.iter().any(|(_, t)| {
                let s = to_string(t);
                s.contains("f32 func_8031823C(void *);")
                    && s.contains("M2C_UNK func_802D0154(f32 *, f32, M2C_UNK);")
                    && s.contains("temp_fv0 = func_8031823C(sp80);")
                    && s.contains("func_802D0154(&sp40, temp_fv0, 0x7A);")
            }),
            "expected local-capture variant with retyped prototypes"
        );
        assert!(
            res.iter().any(|(_, t)| {
                let s = to_string(t);
                s.contains("f32 func_8031823C(void *);")
                    && s.contains("M2C_UNK func_802D0154(f32 *, f32, M2C_UNK);")
                    && s.contains("func_802D0154(&sp40, func_8031823C(sp80), 0x7A);")
            }),
            "expected nested-call variant with retyped prototypes"
        );
    }

    #[test]
    fn skips_when_second_call_has_no_placeholder_float_arg() {
        let src = cs(
            "void func_8031823C(void *);\n\
             void func_802D0154(void *, f32);\n\
             void f(void *p, f32 x) {\n\
                 func_8031823C(p);\n\
                 func_802D0154(p, x);\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }
}
