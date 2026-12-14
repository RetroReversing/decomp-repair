//! Rust-only repair: extract a consecutive run of 3+ calls to the same callee
//! (together with any run-only pure cast/arithmetic temporaries) into a
//! `static inline` helper function.
//!
//! Under IDO 7.1 NCC (`ido-7.1-ncc -O2`), a repeated vertex/command call sequence
//! such as a 4-call quad builder (`func_8021F35C(-sz, -sz, ...)` ... `func_8021F35C(sz, -sz, ...)`)
//! behaves differently in `edgcpfe` + `uopt` when emitted from an inlined C++ helper:
//! 1. Passing an `f32` parameter `arg3` into the helper creates a local parameter web
//!    that `uopt` allocates to callee-saved `$f20` without any `arg3 = arg3_in;` copy
//!    scaffolding (avoiding the 1950-point stack spill of `$a3`).
//! 2. Inlining the run-only `(s32)-sz` / `(s32)sz` temporaries inside the helper flips
//!    `uopt`'s `$s0`/`$s1` coloring so `(s32)-sz` takes `$s0` and `(s32)sz` takes `$s1`
//!    (50 -> 0 on `func_8029EB14` under `ido-7.1-ncc`, and 1950 -> 0 from the clean
//!    no-copy source).
//!
//! When one of the helper's arguments comes from a single-use parameter-copy local
//! (`T x; x = x_in;`) whose only uses were inside the extracted run, this module also
//! emits the combined variant that drops the copy scaffolding and passes `x_in`
//! directly to the helper.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::{cs, escape, RustRepairMeta};
use std::collections::{HashMap, HashSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "repeated_call_inline_helper",
    families: &["repeated_call_inline_helper"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "repeated_call_inline_helper";
const MIN_CALLS: usize = 3;
const MAX_CALLS: usize = 16;
const MAX_FREE_VARS: usize = 4;
const LIMIT: usize = 4;

fn to_string(s: &[char]) -> String {
    s.iter().collect()
}

const SCALAR_TYPE: &str = r"(?:(?:const|unsigned|signed)\s+)*(?:void|char|short|int|long|float|double|[su](?:8|16|32|64)|f(?:32|64)|M2C_UNK(?:8|16|32)?)(?:\s*\*+)?";

#[derive(Clone, Debug)]
struct DeclInfo {
    ty: String,
    start: usize,
    end: usize,
}

#[derive(Clone, Debug)]
struct StmtLine {
    start: usize,
    end: usize,
    indent: String,
    text: String,
}

fn parse_params(clean: &[char], fn_start: usize, opening: usize) -> HashMap<String, String> {
    let mut params = HashMap::new();
    let header = slice(clean, fn_start, opening);
    let Some(lp) = header.iter().position(|&c| c == '(') else {
        return params;
    };
    let Some(rp) = header.iter().rposition(|&c| c == ')') else {
        return params;
    };
    if rp <= lp + 1 {
        return params;
    }
    let inside = to_string(&header[lp + 1..rp]);
    let param_re = re(&format!(r"^\s*({SCALAR_TYPE})\s*({IDENT})\s*$"));
    for part in inside.split(',') {
        let pchars = cs(part);
        if let Some(m) = param_re.search(&pchars, 0) {
            let ty = to_string(group(&pchars, &m, 1)).trim().to_string();
            let name = to_string(group(&pchars, &m, 2));
            params.insert(name, ty);
        }
    }
    params
}

fn parse_locals(clean: &[char], opening: usize, end: usize) -> HashMap<String, DeclInfo> {
    let mut locals = HashMap::new();
    let body_start = opening + 1;
    let body_end = end.saturating_sub(1);
    let decl_re = re_m(&format!(
        r"^[ \t]*({SCALAR_TYPE})\s*({IDENT})[ \t]*;[ \t]*\r?\n?"
    ));
    let mut depth = 0i32;
    let mut i = body_start;
    while i < body_end {
        let line_start = i;
        while i < body_end && clean[i] != '\n' {
            i += 1;
        }
        let line_end = if i < body_end { i + 1 } else { i };
        let line = &clean[line_start..line_end];
        if depth == 0 {
            if let Some(m) = decl_re.search(line, 0) {
                if m[0] == Some(0) && m[1] == Some(line.len()) {
                    let ty = to_string(group(line, &m, 1)).trim().to_string();
                    let name = to_string(group(line, &m, 2));
                    locals.entry(name).or_insert(DeclInfo {
                        ty,
                        start: line_start,
                        end: line_end,
                    });
                }
            }
        }
        for &c in line {
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
            }
        }
        i = line_end;
    }
    locals
}

fn collect_top_level_lines(clean: &[char], source: &[char], opening: usize, end: usize) -> Vec<StmtLine> {
    let mut out = vec![];
    let body_start = opening + 1;
    let body_end = end.saturating_sub(1);
    let mut depth = 0i32;
    let mut i = body_start;
    while i < body_end {
        let line_start = i;
        while i < body_end && clean[i] != '\n' {
            i += 1;
        }
        let line_end = if i < body_end { i + 1 } else { i };
        let clean_line = &clean[line_start..line_end];
        let mut opens = 0i32;
        let mut closes = 0i32;
        for &c in clean_line {
            if c == '{' {
                opens += 1;
            } else if c == '}' {
                closes += 1;
            }
        }
        if depth == 0 && opens == 0 && closes == 0 {
            let raw = to_string(&source[line_start..line_end]);
            let trimmed = raw.trim();
            if !trimmed.is_empty() && trimmed.ends_with(';') {
                let indent: String = raw.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
                out.push(StmtLine {
                    start: line_start,
                    end: line_end,
                    indent,
                    text: trimmed.to_string(),
                });
            }
        }
        depth += opens - closes;
        i = line_end;
    }
    out
}

fn count_ident_occurrences(text: &[char], ident: &str) -> usize {
    let esc = to_string(&escape(&cs(ident)));
    let pat = re(&format!(r"\b{esc}\b"));
    finditer(&pat, text, 0, text.len()).len()
}

fn replace_ident(text: &str, ident: &str, replacement: &str) -> String {
    let chars = cs(text);
    let esc = to_string(&escape(&cs(ident)));
    let pat = re(&format!(r"\b{esc}\b"));
    let matches = finditer(&pat, &chars, 0, chars.len());
    if matches.is_empty() {
        return text.to_string();
    }
    let mut edits = vec![];
    for m in matches {
        edits.push((m[0].unwrap(), m[1].unwrap(), cs(replacement)));
    }
    to_string(&edit(&chars, &edits))
}

fn is_pure_temp_rhs(rhs: &str) -> bool {
    // Reject calls, pointer derefs, array indexing, field accesses, or side effects.
    if rhs.contains("->")
        || rhs.contains('[')
        || rhs.contains("++")
        || rhs.contains("--")
        || rhs.contains('=')
        || rhs.contains("M2C_FIELD")
        || rhs.contains('&')
    {
        return false;
    }
    // Reject function calls `ident(` (but allow casts `(s32) ...` and grouping `(...)`).
    let call_re = re(&format!(r"\b{IDENT}\s*\("));
    let rhs_c = cs(rhs);
    if call_re.search(&rhs_c, 0).is_some() {
        return false;
    }
    // Reject unary dereference `*` (keep binary multiply? conservative: reject `*` altogether).
    if rhs.contains('*') {
        return false;
    }
    true
}

fn line_start_offset(source: &[char], pos: usize) -> usize {
    let mut p = pos;
    while p > 0 && source[p - 1] != '\n' {
        p -= 1;
    }
    p
}

fn locate_fn(source: &[char], name: &[char]) -> Option<(Vec<char>, usize, usize, usize)> {
    if let (Some((fn_start, _)), Some(part)) = (find(source, name), view(source, name)) {
        return Some((part.clean, fn_start, part.opening, part.end));
    }
    let clean = blank(source);
    let esc = to_string(&escape(name));
    let def_re = re(&format!(r"\b{esc}\s*\([^{{}};]*\)\s*\{{"));
    let m = def_re.search(&clean, 0)?;
    let opening = m[1].unwrap() - 1;
    let end = close(&clean, opening, '{', '}')?;
    let fn_start = line_start_offset(&clean, m[0].unwrap());
    Some((clean, fn_start, opening, end))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((clean_vec, fn_start, opening, end)) = locate_fn(source, name) else {
        return vec![];
    };
    let clean = &clean_vec;
    let params = parse_params(clean, fn_start, opening);
    let locals = parse_locals(clean, opening, end);
    let stmts = collect_top_level_lines(clean, source, opening, end);
    if stmts.len() < MIN_CALLS {
        return vec![];
    }

    let call_stmt_re = re(&format!(r"^({IDENT})\s*\((.*)\)\s*;$"));
    let assign_stmt_re = re(&format!(r"^({IDENT})\s*=\s*(.+)\s*;$"));
    let ident_re = re(&format!(r"\b({IDENT})\b"));
    let body_slice = &clean[opening + 1..end.saturating_sub(1)];

    // Classify each top-level statement.
    #[derive(Clone, Debug)]
    enum Kind {
        Call(String),
        PureAssign(String, String),
        Other,
    }
    let kinds: Vec<Kind> = stmts
        .iter()
        .map(|st| {
            let tc = cs(&st.text);
            if let Some(m) = call_stmt_re.search(&tc, 0) {
                let callee = to_string(group(&tc, &m, 1));
                if !matches!(callee.as_str(), "if" | "while" | "for" | "switch" | "return") {
                    return Kind::Call(callee);
                }
            }
            if let Some(m) = assign_stmt_re.search(&tc, 0) {
                let lhs = to_string(group(&tc, &m, 1));
                let rhs = to_string(group(&tc, &m, 2)).trim().to_string();
                if locals.contains_key(&lhs) && !params.contains_key(&lhs) && is_pure_temp_rhs(&rhs)
                {
                    return Kind::PureAssign(lhs, rhs);
                }
            }
            Kind::Other
        })
        .collect();

    // Find maximal runs of calls to the same callee (possibly interleaved with PureAssign).
    let mut out = vec![];
    let mut seen: HashSet<Vec<char>> = HashSet::new();

    let insert_pos = line_start_offset(source, fn_start);
    let mut helper_idx = 0usize;
    let mut i = 0usize;

    while i < stmts.len() && out.len() < LIMIT * 2 {
        // Look for the start of a call run (either a Call or a PureAssign immediately followed by a Call).
        let callee_opt = match &kinds[i] {
            Kind::Call(c) => Some(c.clone()),
            Kind::PureAssign(_, _) => {
                // Peek ahead through consecutive PureAssigns to see if a Call follows.
                let mut k = i + 1;
                while k < stmts.len() && matches!(kinds[k], Kind::PureAssign(_, _)) {
                    k += 1;
                }
                if k < stmts.len() {
                    if let Kind::Call(c) = &kinds[k] {
                        Some(c.clone())
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            Kind::Other => None,
        };
        let Some(callee) = callee_opt else {
            i += 1;
            continue;
        };

        // Extend run while statements are Call(callee) or PureAssign (and contiguous in source).
        let mut j = i;
        let mut last_call_idx = None;
        let mut call_count = 0usize;
        while j < stmts.len() {
            if j > i && stmts[j].start != stmts[j - 1].end {
                // Allow blank lines between statements, but not non-statement lines.
                let gap = &clean[stmts[j - 1].end..stmts[j].start];
                if gap.iter().any(|c| !c.is_whitespace()) {
                    break;
                }
            }
            match &kinds[j] {
                Kind::Call(c) if c == &callee => {
                    call_count += 1;
                    last_call_idx = Some(j);
                    j += 1;
                }
                Kind::PureAssign(_, _) => {
                    j += 1;
                }
                _ => break,
            }
        }
        let Some(end_idx) = last_call_idx else {
            i += 1;
            continue;
        };
        if call_count < MIN_CALLS || call_count > MAX_CALLS {
            i = end_idx + 1;
            continue;
        }

        // Validate that every PureAssign inside [i..=end_idx] is a run-only local:
        // total occurrences in body == 1 (decl) + occurrences inside [i..=end_idx].
        let run_start = stmts[i].start;
        let run_end = stmts[end_idx].end;
        let run_clean = &clean[run_start..run_end];
        let mut temp_defs: Vec<(String, String)> = vec![];
        let mut temp_names: HashSet<String> = HashSet::new();
        let mut valid_run = true;
        for idx in i..=end_idx {
            if let Kind::PureAssign(lhs, rhs) = &kinds[idx] {
                if !temp_names.insert(lhs.clone()) {
                    valid_run = false;
                    break;
                }
                let total_in_body = count_ident_occurrences(body_slice, lhs);
                let in_run = count_ident_occurrences(run_clean, lhs);
                // Expected: 1 in declaration + in_run inside the run.
                if total_in_body != 1 + in_run || in_run < 2 {
                    valid_run = false;
                    break;
                }
                temp_defs.push((lhs.clone(), rhs.clone()));
            }
        }
        if !valid_run {
            i = if matches!(kinds[i], Kind::PureAssign(_, _)) { i + 1 } else { end_idx + 1 };
            continue;
        }

        // Build the inlined call lines.
        let mut call_lines: Vec<String> = vec![];
        for idx in i..=end_idx {
            if matches!(kinds[idx], Kind::Call(_)) {
                let mut line = stmts[idx].text.clone();
                for (lhs, rhs) in &temp_defs {
                    line = replace_ident(&line, lhs, rhs);
                }
                call_lines.push(line);
            }
        }

        // Collect free variables (params or locals of the enclosing function) in order of appearance.
        let mut free_vars: Vec<(String, String)> = vec![];
        let mut free_seen: HashSet<String> = HashSet::new();
        let mut bad_free = false;
        for line in &call_lines {
            let lc = cs(line);
            for m in finditer(&ident_re, &lc, 0, lc.len()) {
                let id = to_string(group(&lc, &m, 1));
                if id == callee || free_seen.contains(&id) {
                    continue;
                }
                if let Some(ty) = params.get(&id) {
                    free_seen.insert(id.clone());
                    free_vars.push((id, ty.clone()));
                } else if let Some(d) = locals.get(&id) {
                    if temp_names.contains(&id) {
                        bad_free = true;
                        break;
                    }
                    free_seen.insert(id.clone());
                    free_vars.push((id, d.ty.clone()));
                }
            }
            if bad_free {
                break;
            }
        }
        if bad_free || free_vars.is_empty() || free_vars.len() > MAX_FREE_VARS {
            i = if matches!(kinds[i], Kind::PureAssign(_, _)) { i + 1 } else { end_idx + 1 };
            continue;
        }

        // Build helper definition and call statement.
        let helper_name = format!("__repair_call_run_{helper_idx}");
        helper_idx += 1;
        let param_list = free_vars
            .iter()
            .map(|(v, ty)| format!("{ty} {v}"))
            .collect::<Vec<_>>()
            .join(", ");
        let helper_body = call_lines
            .iter()
            .map(|l| format!("    {l}\n"))
            .collect::<String>();
        let helper_def = format!(
            "static inline void {helper_name}({param_list}) {{\n{helper_body}}}\n\n"
        );
        let arg_list = free_vars
            .iter()
            .map(|(v, _)| v.clone())
            .collect::<Vec<_>>()
            .join(", ");
        let indent = &stmts[i].indent;
        let call_replacement = format!("{indent}{helper_name}({arg_list});\n");

        // Edits: insert helper before function, delete inlined temp decls, replace run with call.
        let mut edits: Vec<(usize, usize, Vec<char>)> = vec![
            (insert_pos, insert_pos, cs(&helper_def)),
            (run_start, run_end, cs(&call_replacement)),
        ];
        for (lhs, _) in &temp_defs {
            if let Some(d) = locals.get(lhs) {
                edits.push((d.start, d.end, vec![]));
            }
        }
        edits.sort_by_key(|e| e.0);
        let cand1 = edit(source, &edits);
        if cand1 != source && seen.insert(cand1.clone()) {
            out.push((cs(FAMILY), cand1));
        }

        // Also check if any free var is a local copy of a parameter (`v = p;`) whose only uses
        // were inside this run. If so, drop the copy scaffolding and pass `p` directly.
        let mut copy_drops: Vec<(String, String, usize, usize, usize, usize)> = vec![];
        for (v, v_ty) in &free_vars {
            if params.contains_key(v) {
                continue;
            }
            let Some(d) = locals.get(v) else {
                continue;
            };
            // Find a single `v = p;` statement outside the run where `p` is a parameter of same type.
            let mut found_assign = None;
            for (k, st) in stmts.iter().enumerate() {
                if k >= i && k <= end_idx {
                    continue;
                }
                let tc = cs(&st.text);
                if let Some(m) = assign_stmt_re.search(&tc, 0) {
                    let lhs = to_string(group(&tc, &m, 1));
                    let rhs = to_string(group(&tc, &m, 2)).trim().to_string();
                    if lhs == *v && params.get(&rhs).map(|t| t == v_ty).unwrap_or(false) {
                        // Ensure `v` is only referenced in decl (1) + this assign (1) + run.
                        let total_v = count_ident_occurrences(body_slice, v);
                        let in_run_v = count_ident_occurrences(run_clean, v);
                        let total_p = count_ident_occurrences(body_slice, &rhs);
                        if total_v == 2 + in_run_v && total_p == 1 {
                            found_assign = Some((rhs, st.start, st.end));
                            break;
                        }
                    }
                }
            }
            if let Some((p, as_start, as_end)) = found_assign {
                copy_drops.push((v.clone(), p, d.start, d.end, as_start, as_end));
            }
        }

        if !copy_drops.is_empty() {
            let mut arg_list2 = vec![];
            for (v, _) in &free_vars {
                if let Some((_, p, _, _, _, _)) = copy_drops.iter().find(|c| c.0 == *v) {
                    arg_list2.push(p.clone());
                } else {
                    arg_list2.push(v.clone());
                }
            }
            let call_replacement2 = format!("{indent}{helper_name}({});\n", arg_list2.join(", "));
            let mut edits2: Vec<(usize, usize, Vec<char>)> = vec![
                (insert_pos, insert_pos, cs(&helper_def)),
                (run_start, run_end, cs(&call_replacement2)),
            ];
            for (lhs, _) in &temp_defs {
                if let Some(d) = locals.get(lhs) {
                    edits2.push((d.start, d.end, vec![]));
                }
            }
            for (_, _, ds, de, as_s, as_e) in &copy_drops {
                edits2.push((*ds, *de, vec![]));
                edits2.push((*as_s, *as_e, vec![]));
            }
            edits2.sort_by_key(|e| e.0);
            let cand2 = edit(source, &edits2);
            if cand2 != source && seen.insert(cand2.clone()) {
                out.push((cs(FAMILY), cand2));
            }
        }

        i = end_idx + 1;
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_call_inline_helper.variants" => {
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
    fn extracts_repeated_call_run_and_drops_param_copy() {
        let src = cs(
            "s16 vtx(s32, s32, s32, s32, s32, s32, s32, s32, s32);\n\
void begin(void);\n\
void end(void);\n\
s32 draw(u8 *arg0, f32 arg1, f32 arg2, f32 arg3_in) {\n\
    f32 arg3;\n\
    s32 temp_ft0;\n\
    s32 temp_ft5;\n\
    s32 temp_s2;\n\
    arg3 = arg3_in;\n\
    temp_s2 = (s32) arg1;\n\
    begin();\n\
    temp_ft5 = (s32) -arg3;\n\
    vtx(temp_ft5, temp_ft5, 0, -0x400, -0x400, 0xFF, 0xFF, 0xFF, temp_s2);\n\
    temp_ft0 = (s32) arg3;\n\
    vtx(temp_ft5, temp_ft0, 0, -0x400, 0x3E0, 0xFF, 0xFF, 0xFF, temp_s2);\n\
    vtx(temp_ft0, temp_ft0, 0, 0x3E0, 0x3E0, 0xFF, 0xFF, 0xFF, temp_s2);\n\
    vtx(temp_ft0, temp_ft5, 0, 0x3E0, -0x400, 0xFF, 0xFF, 0xFF, temp_s2);\n\
    end();\n\
    return 1;\n\
}\n",
        );
        let res = variants(&src, &cs("draw"));
        assert_eq!(res.len(), 2);
        let c1 = to_string(&res[0].1);
        assert!(c1.contains("static inline void __repair_call_run_0(f32 arg3, s32 temp_s2)"));
        assert!(c1.contains("vtx((s32) -arg3, (s32) -arg3, 0, -0x400, -0x400, 0xFF, 0xFF, 0xFF, temp_s2);"));
        assert!(c1.contains("__repair_call_run_0(arg3, temp_s2);"));
        assert!(!c1.contains("temp_ft5"));
        assert!(!c1.contains("temp_ft0"));

        let c2 = to_string(&res[1].1);
        assert!(c2.contains("__repair_call_run_0(arg3_in, temp_s2);"));
        assert!(!c2.contains("arg3 = arg3_in;"));
    }

    #[test]
    fn works_inside_extern_c_block() {
        let src = cs(
            "#ifdef __cplusplus\nextern \"C\" {\n#endif\n\
s16 vtx(s32, s32, s32);\n\
s32 draw(f32 arg3_in, s32 a) {\n\
    f32 arg3;\n\
    s32 t0;\n\
    s32 t1;\n\
    arg3 = arg3_in;\n\
    t0 = (s32) -arg3;\n\
    vtx(t0, t0, a);\n\
    t1 = (s32) arg3;\n\
    vtx(t0, t1, a);\n\
    vtx(t1, t1, a);\n\
    vtx(t1, t0, a);\n\
    return 1;\n\
}\n\
#ifdef __cplusplus\n}\n#endif\n",
        );
        let res = variants(&src, &cs("draw"));
        assert_eq!(res.len(), 2);
        let c2 = to_string(&res[1].1);
        assert!(c2.contains("static inline void __repair_call_run_0(f32 arg3, s32 a)"));
        assert!(c2.contains("__repair_call_run_0(arg3_in, a);"));
        assert!(!c2.contains("arg3 = arg3_in;"));
    }

    #[test]
    fn skips_short_call_runs() {
        let src = cs(
            "void vtx(s32, s32);\n\
void draw(s32 a, s32 b) {\n\
    vtx(a, b);\n\
    vtx(b, a);\n\
}\n",
        );
        let res = variants(&src, &cs("draw"));
        assert!(res.is_empty());
    }
}
