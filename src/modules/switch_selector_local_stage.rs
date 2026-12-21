//! Rust-only repair: stage a direct `switch (expr)` selector into an `s32` local, or unshift a
//! pre-subtracted selector (`s32 idx = expr - K; switch (idx)`) back to `s32 idx = expr; switch (idx)`
//! with shifted `case` labels (and optionally drop a trailing dummy empty `case N: break;`).
//!
//! Under IDO (`ido-6.0-tables4`, `ido-7.1` `-O2`), switching directly on a global (`switch (sGameMode)`)
//! loads the global into `$t6` and subtracts the case base into `$t7` (8 regalloc diffs, score 40 on
//! `releaseEnemyModel`), whereas staging it into an `s32` local (`s32 mode = sGameMode; switch (mode)`)
//! loads the local into `$v0` and subtracts the case base into `$t6` (exact match, score 0).
//! Conversely, saved bests that pre-subtracted the base (`s32 idx = sGameMode - 0x10; switch (idx)`)
//! overwrite `$v0` in place (`addiu $v0, $v0, -0x10`, score 15) and often carry a dummy 5th
//! `case 4: break;` added to force a jump table under stock IDO (score 160); unshifting the selector
//! back to `s32 idx = sGameMode;` with `case 0x10..0x13` and dropping the dummy case closes 160 -> 0.
use super::aero_text::{match_close, text};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_selector_local_stage",
    families: &["switch_selector_local_stage", "switch_selector_unshift"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY_STAGE: &str = "switch_selector_local_stage";
const FAMILY_UNSHIFT: &str = "switch_selector_unshift";
const LIMIT: usize = 8;

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else { return false };
    (first.is_ascii_alphabetic() || first == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn parse_int(s: &str) -> Option<(i64, bool)> {
    let t = s.trim().trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
    let (neg, rest) = match t.strip_prefix('-') {
        Some(r) => (true, r.trim()),
        None => (false, t),
    };
    let (val, hex) = if let Some(h) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        (i64::from_str_radix(h, 16).ok()?, true)
    } else {
        (rest.parse::<i64>().ok()?, false)
    };
    Some((if neg { -val } else { val }, hex))
}

fn format_int(val: i64, hex: bool) -> String {
    if hex && val >= 0 {
        format!("0x{val:X}")
    } else {
        val.to_string()
    }
}

/// Collect parameter and top-level local variable names declared in the function.
fn local_and_param_names(clean: &[char], opening: usize, end: usize, name: &[char]) -> Vec<String> {
    let mut names = vec![];
    let head = &clean[..opening];
    let pat = format!(r"\b{}\s*\(", name.iter().collect::<String>());
    if let Some(at) = finditer(&re(&pat), head, 0, head.len()).last().map(|m| m[1].unwrap()) {
        let list = text(head, at, head.len());
        let list = list.rsplit_once(')').map(|(l, _)| l.to_string()).unwrap_or(list);
        for param in list.split(',') {
            let trimmed = param.trim();
            if trimmed.is_empty() || trimmed == "void" {
                continue;
            }
            if let Some(last) = trimmed.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').rfind(|w| !w.is_empty()) {
                if is_ident(last) {
                    names.push(last.to_string());
                }
            }
        }
    }
    let decl_re = re_m(r"^[ \t]*(?:register\s+|const\s+|volatile\s+|unsigned\s+|signed\s+|struct\s+\w+\s+|union\s+\w+\s+|enum\s+\w+\s+)*[A-Za-z_]\w*[\s*]+([A-Za-z_]\w*)\s*(?:=|;|\[)");
    for m in finditer(&decl_re, clean, opening + 1, end) {
        if let (Some(s), Some(e)) = (m[2], m[3]) {
            let w = text(clean, s, e);
            if !matches!(w.as_str(), "return" | "goto" | "else" | "case" | "default" | "break" | "continue") {
                names.push(w);
            }
        }
    }
    names
}

fn fresh_name(clean: &[char], opening: usize, end: usize) -> String {
    let body = text(clean, opening, end);
    for cand in ["_sel", "_sel1", "_sel2", "_switch_sel", "_switch_sel1"] {
        if !body.contains(cand) {
            return cand.to_string();
        }
    }
    "_switch_sel_local".to_string()
}

fn line_indent(source: &[char], pos: usize) -> String {
    let mut line_start = pos;
    while line_start > 0 && source[line_start - 1] != '\n' {
        line_start -= 1;
    }
    let mut end = line_start;
    while end < pos && (source[end] == ' ' || source[end] == '\t') {
        end += 1;
    }
    text(source, line_start, end)
}

/// True when only whitespace and declarations precede `pos` inside the function body.
fn at_block_decl_zone(clean: &[char], opening: usize, pos: usize) -> bool {
    let prefix = text(clean, opening + 1, pos);
    for line in prefix.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        // Simple heuristic: a statement has '(' or starts with control-flow keywords,
        // or is an assignment without a leading type word.
        if !t.ends_with(';') || t.contains('(') || t.starts_with("if") || t.starts_with("for") || t.starts_with("while") || t.starts_with("do") || t.starts_with("switch") || t.starts_with("return") || t.starts_with("goto") {
            return false;
        }
        // Must have at least two tokens before '=' or ';' (type + name).
        let lhs = t.split('=').next().unwrap_or(t).trim().trim_end_matches(';');
        if lhs.split_whitespace().count() < 2 {
            return false;
        }
    }
    true
}

fn body_mentions_ident(clean: &[char], start: usize, end: usize, ident: &str) -> bool {
    let pat = format!(r"(?<![\w.])(?<!->)\b{ident}\b");
    finditer(&re(&pat), clean, start, end).into_iter().next().is_some()
}

/// Find top-level `case <int>:` positions inside a switch body `{ ... }`, skipping nested switches.
fn top_level_cases(clean: &[char], body_open: usize, body_close: usize) -> Vec<(usize, usize, usize, i64, bool)> {
    // Returns (case_kw_start, num_start, num_end, value, is_hex)
    let mut nested = vec![];
    for m in finditer(&re(r"\bswitch\s*\("), clean, body_open + 1, body_close) {
        let op = m[1].unwrap() - 1;
        let Some(cl) = match_close(clean, op) else { continue };
        let Some(bo) = (cl + 1..body_close).find(|&i| !clean[i].is_whitespace()) else { continue };
        if clean[bo] == '{' {
            if let Some(bc) = match_close(clean, bo) {
                nested.push((bo, bc));
            }
        }
    }
    let mut out = vec![];
    let case_re = re(r"\bcase\s+(-?(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*)\s*:");
    for m in finditer(&case_re, clean, body_open + 1, body_close) {
        let cs_start = m[0].unwrap();
        if nested.iter().any(|&(ns, ne)| cs_start > ns && cs_start < ne) {
            continue;
        }
        let (ns, ne) = (m[2].unwrap(), m[3].unwrap());
        let num_str = text(clean, ns, ne);
        if let Some((val, is_hex)) = parse_int(&num_str) {
            out.push((cs_start, ns, ne, val, is_hex));
        }
    }
    out
}

/// If the last case in the switch is an empty `case N: break;` preceded by a case ending in
/// `break;`, `return ...;`, or `goto ...;`, return the character span to delete it.
fn trailing_empty_case_span(clean: &[char], cases: &[(usize, usize, usize, i64, bool)], body_close: usize) -> Option<(usize, usize)> {
    if cases.len() < 2 {
        return None;
    }
    let &(last_start, _, last_num_end, _, _) = cases.last()?;
    let colon = (last_num_end..body_close).find(|&i| clean[i] == ':')?;
    let tail = text(clean, colon + 1, body_close);
    if tail.trim() != "break;" {
        return None;
    }
    // Check that the preceding case does not fall through into this empty case.
    let prev_end = last_start;
    let prev_text = text(clean, cases[cases.len() - 2].0, prev_end);
    let prev_trimmed = prev_text.trim_end();
    if !(prev_trimmed.ends_with("break;") || prev_trimmed.ends_with("return;") || prev_trimmed.contains("return ") || prev_trimmed.contains("goto ")) {
        return None;
    }
    // Delete from the start of the line of `case N:` through the end of the `break;` line.
    let mut del_start = last_start;
    while del_start > 0 && (clean[del_start - 1] == ' ' || clean[del_start - 1] == '\t') {
        del_start -= 1;
    }
    let mut del_end = body_close;
    while del_end > colon && clean[del_end - 1] != '\n' {
        del_end -= 1;
    }
    if del_end <= del_start {
        del_end = body_close;
    }
    Some((del_start, del_end))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let locals = local_and_param_names(clean, part.opening, part.end, name);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];

    // 1. Pre-subtracted selector unshifting:
    //    `s32 idx = <base> - K; switch (idx) { case 0: ... }` -> `s32 idx = <base>; switch (idx) { case K: ... }`
    let unshift_re = re_m(r"(^[ \t]*(?:[A-Za-z_]\w*[\s*]+)?([A-Za-z_]\w*)\s*=\s*)([^;{}\n]+?)\s*-\s*((?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*)\s*;\s*switch\s*\(\s*([A-Za-z_]\w*)\s*\)\s*\{");
    for m in finditer(&unshift_re, clean, part.opening, part.end) {
        if out.len() >= LIMIT {
            break;
        }
        let var_lhs = text(clean, m[4].unwrap(), m[5].unwrap());
        let var_sw = text(clean, m[10].unwrap(), m[11].unwrap());
        if var_lhs != var_sw {
            continue;
        }
        let base_s = m[6].unwrap();
        let base_e = m[7].unwrap();
        let k_s = m[8].unwrap();
        let k_e = m[9].unwrap();
        let Some((k_val, k_hex)) = parse_int(&text(clean, k_s, k_e)) else { continue };
        if k_val == 0 {
            continue;
        }
        let body_open = m[1].unwrap() - 1;
        let Some(body_close) = match_close(clean, body_open) else { continue };
        if body_mentions_ident(clean, body_open + 1, body_close, &var_sw) {
            continue;
        }
        let cases = top_level_cases(clean, body_open, body_close);
        if cases.is_empty() {
            continue;
        }
        // Build unshift edits: replace `<base> - <K>` with `<base>`, and shift every case label by `+ k_val`.
        let mut edits: Vec<Edit> = vec![(base_e, k_e, vec![])];
        for &(_, ns, ne, val, c_hex) in &cases {
            let new_val = val + k_val;
            let use_hex = k_hex || c_hex;
            edits.push((ns, ne, cs(&format_int(new_val, use_hex))));
        }
        let cand_unshift = edit(source, &edits);
        out.push((cs(FAMILY_UNSHIFT), cand_unshift));

        // If there is a trailing empty `case N: break;`, also emit the combined unshift + drop-dummy-case variant.
        if let Some((del_s, del_e)) = trailing_empty_case_span(clean, &cases, body_close) {
            let mut combined_edits: Vec<Edit> = vec![(base_e, k_e, vec![])];
            for &(_, ns, ne, val, c_hex) in &cases[..cases.len() - 1] {
                let new_val = val + k_val;
                let use_hex = k_hex || c_hex;
                combined_edits.push((ns, ne, cs(&format_int(new_val, use_hex))));
            }
            combined_edits.push((del_s, del_e, vec![]));
            out.push((cs(FAMILY_UNSHIFT), edit(source, &combined_edits)));
        }
    }

    // 2. Direct selector staging:
    //    `switch (<expr>) { ... }` -> `s32 _sel = <expr>; switch (_sel) { ... }`
    let sw_re = re(r"\bswitch\s*\(");
    let sel_name = fresh_name(clean, part.opening, part.end);
    for m in finditer(&sw_re, clean, part.opening, part.end) {
        if out.len() >= LIMIT {
            break;
        }
        let sw_start = m[0].unwrap();
        let open = m[1].unwrap() - 1;
        let Some(close) = match_close(clean, open) else { continue };
        let expr_raw = text(source, open + 1, close);
        let expr = expr_raw.trim();
        if expr.is_empty() || expr.contains(';') || expr.contains('{') || expr.contains('}') {
            continue;
        }
        // Skip if the selector is already a declared local variable or parameter.
        if is_ident(expr) && locals.iter().any(|l| l == expr) {
            continue;
        }
        let indent = line_indent(source, sw_start);
        let cand = if at_block_decl_zone(clean, part.opening, sw_start) {
            let prefix = format!("s32 {sel_name} = {expr};\n{indent}");
            edit(source, &[(sw_start, sw_start, cs(&prefix)), (open + 1, close, cs(&sel_name))])
        } else {
            let decl = format!("\n    s32 {sel_name};");
            let assign = format!("{sel_name} = {expr};\n{indent}");
            edit(
                source,
                &[
                    (part.opening + 1, part.opening + 1, cs(&decl)),
                    (sw_start, sw_start, cs(&assign)),
                    (open + 1, close, cs(&sel_name)),
                ],
            )
        };
        out.push((cs(FAMILY_STAGE), cand));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_selector_local_stage.variants" => {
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

    #[test]
    fn stages_global_switch_selector_into_s32_local() {
        let src = cs(
            "extern u8 sGameMode;\nvoid f(void *arg0) {\n    switch (sGameMode) {\n    case 0x10:\n        g0(arg0);\n        break;\n    case 0x11:\n        g1(arg0);\n        break;\n    }\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        assert_eq!(s(&res[0].0), FAMILY_STAGE);
        let out = s(&res[0].1);
        assert!(out.contains("s32 _sel = sGameMode;\n    switch (_sel) {"));
    }

    #[test]
    fn stages_selector_after_earlier_statements_in_c89_order() {
        let src = cs(
            "extern u8 sGameMode;\nvoid f(void *arg0) {\n    bar(arg0);\n    switch (sGameMode) {\n    case 0x10:\n        g0(arg0);\n        break;\n    }\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let out = s(&res[0].1);
        assert!(out.contains("void f(void *arg0) {\n    s32 _sel;\n    bar(arg0);\n    _sel = sGameMode;\n    switch (_sel) {"));
    }

    #[test]
    fn skips_already_local_selector() {
        let src = cs(
            "extern u8 sGameMode;\nvoid f(void *arg0) {\n    s32 mode = sGameMode;\n    switch (mode) {\n    case 0x10:\n        g0(arg0);\n        break;\n    }\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }

    #[test]
    fn unshifts_pre_subtracted_selector_and_drops_trailing_empty_case() {
        let src = cs(
            "extern u8 sGameMode;\nvoid releaseEnemyModel(void *arg0) {\n    s32 idx = sGameMode - 0x10;\n    switch (idx) {\n    case 0:\n        func_80307D64(*(s32 *)((u8 *)arg0 + 0x1B0));\n        break;\n    case 1:\n        releaseStageResources(*(s32 *)((u8 *)arg0 + 0x1B0), 0x28);\n        break;\n    case 2:\n        func_80305904(*(s32 *)((u8 *)arg0 + 0x1B0));\n        break;\n    case 3:\n        func_80288DE4(*(s32 *)((u8 *)arg0 + 0x1B0));\n        break;\n    case 4:\n        break;\n    }\n}\n",
        );
        let res = variants(&src, &cs("releaseEnemyModel"));
        assert_eq!(res.len(), 2);
        assert_eq!(s(&res[0].0), FAMILY_UNSHIFT);
        let plain_unshift = s(&res[0].1);
        assert!(plain_unshift.contains("s32 idx = sGameMode;\n"));
        assert!(plain_unshift.contains("case 0x10:") && plain_unshift.contains("case 0x13:") && plain_unshift.contains("case 0x14:"));

        let dropped = s(&res[1].1);
        assert!(dropped.contains("s32 idx = sGameMode;\n"));
        assert!(dropped.contains("case 0x10:") && dropped.contains("case 0x13:"));
        assert!(!dropped.contains("case 0x14:"));
    }
}
