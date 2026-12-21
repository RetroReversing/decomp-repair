//! Rust-only repair: fold m2c's strength-reduced parallel-walker `do { ... } while (counter != LIMIT);`
//! loop back into an indexed `for (counter = 0; counter < COUNT; counter++)` loop, and optionally
//! merge disjoint duplicate-load temporaries inside the loop body.
//!
//! Under IDO 7.1 `-O2`, a loop `for (i = 0; i < N; i++)` over an array of stride-`S` elements inside
//! `arg0` (e.g. `arg0->objs[i]` at `+0x414`, size `0x6A0`) is strength-reduced into a byte-offset
//! counter (`var_s3 = 0; ... var_s3 += 0x6A0; while (var_s3 != 0x13E0)`) plus parallel pointer walkers
//! (`var_s2 = arg0; var_s1 = arg0 + 0x414; ... var_s2 += 848; var_s2 += 848; var_s1 += 0x6A0;`).
//! Keeping those walkers as explicit locals distorts uopt's register-allocation priorities, shifting
//! earlier temporaries out of `$s0` into `$s3` (score 375). Folding the parallel walkers back into
//! `for (var_s3 = 0; var_s3 < 3; var_s3++)` and merging consecutive duplicate vtable/field load temps
//! (`temp_s0_5 -> temp_s0_4`) restores `$s0`..`$s4` and matches byte-identically (375 -> 0).
//!
//! Case: `aero-fighters-assaul` `func_802FD728` / `initTrackPaths` (IDO 7.1 `-O2`, 325 insns):
//! saved best 375 -> loop fold alone 348 -> loop fold + duplicate-load temp merge 0.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::scaffold_strip::unfence;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "parallel_walker_strided_for_loop",
    families: &["parallel_walker_strided_for_loop"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "parallel_walker_strided_for_loop";
const ID: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn regex_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if !(c.is_alphanumeric() || c == '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn parse_u64(s: &str) -> Option<u64> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u64>().ok()
    }
}

fn matching(clean: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in clean.iter().enumerate().skip(open) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

fn line_span(t: &[char], s: usize, e: usize) -> (usize, usize) {
    let mut a = s;
    while a > 0 && (t[a - 1] == ' ' || t[a - 1] == '\t') {
        a -= 1;
    }
    let mut b = e;
    while b < t.len() && (t[b] == ' ' || t[b] == '\t') {
        b += 1;
    }
    if (a == 0 || t[a - 1] == '\n') && b < t.len() && t[b] == '\n' {
        (a, b + 1)
    } else {
        (s, e)
    }
}

fn indent_of(t: &[char], pos: usize) -> String {
    let mut a = pos;
    while a > 0 && t[a - 1] != '\n' {
        a -= 1;
    }
    let mut b = a;
    while b < pos && (t[b] == ' ' || t[b] == '\t') {
        b += 1;
    }
    st(&t[a..b])
}

fn word_spans(t: &[char], from: usize, to: usize, name: &str) -> Vec<(usize, usize)> {
    let p = format!(r"(?<![\w.>]){}(?!\w)", regex_escape(name));
    finditer(&re(&p), t, from, to)
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .collect()
}

fn replace_word_in_str(s: &str, name: &str, replacement: &str) -> String {
    let chars = cs(s);
    let spans = word_spans(&chars, 0, chars.len(), name);
    if spans.is_empty() {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + spans.len() * replacement.len());
    let mut cur = 0;
    for (a, b) in spans {
        out.push_str(&st(&chars[cur..a]));
        out.push_str(replacement);
        cur = b;
    }
    out.push_str(&st(&chars[cur..]));
    out
}

#[derive(Clone, Debug)]
struct WalkerInit {
    var: String,
    base: String,
    offset: Option<String>,
    span: (usize, usize),
}

/// Split a slice of C statements (no nested braces) into `(start, end)` spans of `;`-terminated statements.
fn top_level_stmts(clean: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut brace_depth = 0i32;
    let mut paren_depth = 0i32;
    let mut stmt_start: Option<usize> = None;
    for i in from..to {
        let c = clean[i];
        if stmt_start.is_none() && !c.is_whitespace() {
            stmt_start = Some(i);
        }
        match c {
            '{' => brace_depth += 1,
            '}' => {
                brace_depth -= 1;
                if brace_depth == 0 && paren_depth == 0 {
                    if let Some(s) = stmt_start.take() {
                        out.push((s, i + 1));
                    }
                }
            }
            '(' => paren_depth += 1,
            ')' => paren_depth -= 1,
            ';' if brace_depth == 0 && paren_depth == 0 => {
                if let Some(s) = stmt_start.take() {
                    out.push((s, i + 1));
                }
            }
            _ => {}
        }
    }
    out
}

/// Normalize whitespace for comparing RHS expressions.
fn norm_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Merge disjoint local temporaries in `body` assigned the exact same `M2C_FIELD(...)` RHS.
/// Returns `(rewritten_body, removed_temp_names)` if at least one merge occurred.
fn merge_duplicate_load_temps(
    body: &str,
    fn_clean: &[char],
    fn_start: usize,
    fn_end: usize,
    loop_start: usize,
    loop_end: usize,
    skip_vars: &HashSet<String>,
) -> Option<(String, Vec<String>)> {
    let body_chars = cs(body);
    let stmts = top_level_stmts(&body_chars, 0, body_chars.len());
    let assign_re = re(&format!(r"^\s*({ID})\s*=\s*(.+?)\s*;\s*$"));

    // Record (stmt_idx, lhs, norm_rhs) for `T = ...M2C_FIELD(...);`
    let mut loads: Vec<(usize, String, String)> = Vec::new();
    for (idx, &(s, e)) in stmts.iter().enumerate() {
        let seg = &body_chars[s..e];
        if let Some(m) = assign_re.match_at(seg, 0) {
            let lhs = st(&seg[m[2]?..m[3]?]);
            let rhs = st(&seg[m[4]?..m[5]?]);
            if skip_vars.contains(&lhs) || !rhs.contains("M2C_FIELD(") {
                continue;
            }
            loads.push((idx, lhs, norm_ws(&rhs)));
        }
    }
    if loads.len() < 2 {
        return None;
    }

    let mut by_rhs: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    for (idx, lhs, rhs) in loads {
        by_rhs.entry(rhs).or_default().push((idx, lhs));
    }

    let mut rewrites: Vec<(String, String)> = Vec::new();
    let mut merged_away: HashSet<String> = HashSet::new();

    for (_rhs, entries) in by_rhs {
        if entries.len() < 2 {
            continue;
        }
        // Check first temp and each subsequent distinct temp for disjoint lifetimes.
        let (first_idx, first_var) = &entries[0];
        if merged_away.contains(first_var) {
            continue;
        }
        // Ensure first_var is not used outside the loop body.
        let outside_first = word_spans(fn_clean, fn_start, loop_start, first_var).len()
            + word_spans(fn_clean, loop_end, fn_end, first_var).len();
        // Exclude a single declaration line before the loop (1 occurrence).
        if outside_first > 1 {
            continue;
        }

        let mut prev_var = first_var.clone();
        let mut prev_idx = *first_idx;
        for (cur_idx, cur_var) in entries.iter().skip(1) {
            if cur_var == &prev_var || cur_var == first_var || merged_away.contains(cur_var) {
                continue;
            }
            let outside_cur = word_spans(fn_clean, fn_start, loop_start, cur_var).len()
                + word_spans(fn_clean, loop_end, fn_end, cur_var).len();
            if outside_cur > 1 {
                continue;
            }
            // Check prev_var is not used at or after cur_idx, and cur_var is not used before cur_idx.
            let cur_stmt_start = stmts[*cur_idx].0;
            let prev_after = !word_spans(&body_chars, cur_stmt_start, body_chars.len(), &prev_var).is_empty();
            let cur_before = !word_spans(&body_chars, 0, cur_stmt_start, cur_var).is_empty();
            if !prev_after && !cur_before && prev_idx < *cur_idx {
                rewrites.push((cur_var.clone(), first_var.clone()));
                merged_away.insert(cur_var.clone());
                prev_var = cur_var.clone();
                prev_idx = *cur_idx;
            }
        }
    }

    if rewrites.is_empty() {
        return None;
    }

    let mut new_body = body.to_string();
    let mut removed = Vec::new();
    for (from_var, to_var) in rewrites {
        new_body = replace_word_in_str(&new_body, &from_var, &to_var);
        removed.push(from_var);
    }
    Some((new_body, removed))
}

fn find_decl_line_spans(
    text: &[char],
    clean: &[char],
    fn_open: usize,
    fn_end: usize,
    names: &[String],
) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    for name in names {
        let decl_re = re(&format!(
            r"(?m)^[ \t]*[^;\n{{}}]*\b{}\s*;\s*$",
            regex_escape(name)
        ));
        let matches = finditer(&decl_re, clean, fn_open, fn_end);
        if matches.len() == 1 {
            let (a, b) = (matches[0][0].unwrap(), matches[0][1].unwrap());
            spans.push(line_span(text, a, b));
        }
    }
    spans
}

fn rewrite(text: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(text, name) else {
        return vec![];
    };
    let clean = part.clean.clone();
    let mut out = Vec::new();

    let do_re = re(r"\bdo\s*\{");
    let while_re = re(&format!(
        r"\s*while\s*\(\s*({ID})\s*(!=|<)\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\)\s*;"
    ));
    let zero_init_re = re(&format!(r"^({ID})\s*=\s*0\s*;$"));
    let walker_init_re = re(&format!(
        r"^({ID})\s*=\s*({ID})(?:\s*\+\s*(0[xX][0-9A-Fa-f]+|\d+))?\s*;$"
    ));
    let step_re = re(&format!(
        r"^({ID})\s*\+=\s*(0[xX][0-9A-Fa-f]+|\d+)\s*;$"
    ));

    let fn_stmts = top_level_stmts(&clean, part.opening + 1, part.end - 1);

    for m in finditer(&do_re, &clean, part.opening + 1, part.end - 1) {
        let do_start = m[0].unwrap();
        let open_brace = m[1].unwrap() - 1;
        let Some(close_brace) = matching(&clean, open_brace) else {
            continue;
        };
        if close_brace >= part.end {
            continue;
        }
        let Some(wm) = while_re.match_at(&clean, close_brace) else {
            continue;
        };
        let loop_end = wm[1].unwrap();
        let counter = st(&clean[wm[2].unwrap()..wm[3].unwrap()]);
        let limit_str = st(&clean[wm[6].unwrap()..wm[7].unwrap()]);
        let Some(limit_val) = parse_u64(&limit_str) else {
            continue;
        };
        if limit_val == 0 {
            continue;
        }

        // Collect preceding init statements right before `do {`.
        let mut preceding: Vec<(usize, usize)> = fn_stmts
            .iter()
            .copied()
            .filter(|&(_, e)| e <= do_start)
            .collect();
        preceding.reverse();

        let mut counter_init_span: Option<(usize, usize)> = None;
        let mut walkers: Vec<WalkerInit> = Vec::new();
        let mut earliest_init = do_start;

        for (s, e) in preceding {
            let seg = &clean[s..e];
            if let Some(zm) = zero_init_re.match_at(seg, 0) {
                let v = st(&seg[zm[2].unwrap()..zm[3].unwrap()]);
                if v == counter && counter_init_span.is_none() {
                    counter_init_span = Some((s, e));
                    earliest_init = s;
                    continue;
                }
                break;
            }
            if let Some(im) = walker_init_re.match_at(seg, 0) {
                let var = st(&seg[im[2].unwrap()..im[3].unwrap()]);
                let base = st(&seg[im[4].unwrap()..im[5].unwrap()]);
                let offset = im[6].map(|a| st(&seg[a..im[7].unwrap()]));
                if var == counter || var == base || walkers.iter().any(|w| w.var == var) {
                    break;
                }
                walkers.push(WalkerInit {
                    var,
                    base,
                    offset,
                    span: (s, e),
                });
                earliest_init = s;
                continue;
            }
            break;
        }

        if counter_init_span.is_none() || walkers.is_empty() {
            continue;
        }

        // Collect tail `V += K;` steps at the end of the `do` body.
        let body_stmts = top_level_stmts(&clean, open_brace + 1, close_brace - 1);
        if body_stmts.is_empty() {
            continue;
        }
        let mut step_totals: HashMap<String, u64> = HashMap::new();
        let mut step_spellings: HashMap<String, Vec<String>> = HashMap::new();
        let mut tail_count = 0usize;
        for &(s, e) in body_stmts.iter().rev() {
            let seg = &clean[s..e];
            if let Some(sm) = step_re.match_at(seg, 0) {
                let var = st(&seg[sm[2].unwrap()..sm[3].unwrap()]);
                let val_str = st(&seg[sm[4].unwrap()..sm[5].unwrap()]);
                let Some(val) = parse_u64(&val_str) else {
                    break;
                };
                if val == 0 {
                    break;
                }
                if var == counter || walkers.iter().any(|w| w.var == var) {
                    *step_totals.entry(var.clone()).or_insert(0) += val;
                    step_spellings.entry(var).or_default().push(val_str);
                    tail_count += 1;
                    continue;
                }
            }
            break;
        }

        if tail_count == 0 || tail_count >= body_stmts.len() {
            continue;
        }

        let Some(&stride) = step_totals.get(&counter) else {
            continue;
        };
        if stride <= 1 || limit_val % stride != 0 {
            continue;
        }
        let trip_count = limit_val / stride;
        if trip_count < 2 {
            continue;
        }

        // Every walker must be stepped by the exact same total stride.
        if !walkers
            .iter()
            .all(|w| step_totals.get(&w.var).copied() == Some(stride))
        {
            continue;
        }

        let stride_str = match step_spellings.get(&counter) {
            Some(v) if v.len() == 1 => v[0].clone(),
            _ => format!("0x{stride:X}"),
        };

        let body_keep_end = body_stmts[body_stmts.len() - tail_count].0;

        // Safety checks:
        // 1. Counter must not be used in the kept body.
        if !word_spans(&clean, open_brace + 1, body_keep_end, &counter).is_empty() {
            continue;
        }
        // 2. Neither counter nor any walker may be read after the loop.
        if !word_spans(&clean, loop_end, part.end, &counter).is_empty() {
            continue;
        }
        if walkers
            .iter()
            .any(|w| !word_spans(&clean, loop_end, part.end, &w.var).is_empty())
        {
            continue;
        }
        // 3. No walker may be reassigned in the kept body.
        let mut walker_reassigned = false;
        for w in &walkers {
            let wr = re(&format!(
                r"(?<![\w.>*])\b{}\s*(?:=(?!=)|\+=|-=|\*=|/=|%=|\+\+|--)",
                regex_escape(&w.var)
            ));
            if !finditer(&wr, &clean, open_brace + 1, body_keep_end).is_empty() {
                walker_reassigned = true;
                break;
            }
        }
        if walker_reassigned {
            continue;
        }

        // Build rewritten loop body by substituting walkers with `base [+ offset] + counter * stride`.
        let mut body_text = st(&text[open_brace + 1..body_keep_end]);
        // Trim trailing blank lines / spaces before the removed steps, keeping one newline.
        let body_trimmed = body_text.trim_end();
        body_text = format!("{body_trimmed}\n");
        for w in &walkers {
            let expr = match &w.offset {
                Some(off) => format!("{} + {} + {} * {}", w.base, off, counter, stride_str),
                None => format!("({} + {} * {})", w.base, counter, stride_str),
            };
            body_text = replace_word_in_str(&body_text, &w.var, &expr);
        }

        let ind = indent_of(text, do_start);
        let init_replace_start = line_span(text, earliest_init, earliest_init).0;
        let _ = walkers.iter().map(|w| w.span).count();

        let make_loop = |inner: &str| {
            format!(
                "{ind}for ({counter} = 0; {counter} < {trip_count}; {counter}++) {{{inner}{ind}}}"
            )
        };

        let mut skip_vars: HashSet<String> = HashSet::new();
        skip_vars.insert(counter.clone());
        for w in &walkers {
            skip_vars.insert(w.var.clone());
            skip_vars.insert(w.base.clone());
        }

        // Variant 1 (combined): indexed for-loop + merged disjoint duplicate-load temps.
        if let Some((merged_body, removed_temps)) = merge_duplicate_load_temps(
            &body_text,
            &clean,
            part.opening + 1,
            part.end - 1,
            earliest_init,
            loop_end,
            &skip_vars,
        ) {
            let mut edits: Vec<(usize, usize, Text)> =
                vec![(init_replace_start, loop_end, cs(&make_loop(&merged_body)))];
            for (ds, de) in
                find_decl_line_spans(text, &clean, part.opening + 1, earliest_init, &removed_temps)
            {
                edits.push((ds, de, Vec::new()));
            }
            out.push(edit(text, &edits));
        }

        // Variant 2: indexed for-loop alone.
        out.push(edit(
            text,
            &[(init_replace_start, loop_end, cs(&make_loop(&body_text)))],
        ));
    }

    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = Vec::new();
    let mut push = |t: Text| {
        if t != source && !out.iter().any(|(_, o)| *o == t) {
            out.push((cs(FAMILY), t));
        }
    };
    for t in rewrite(source, name) {
        push(t);
    }
    if let Some(open) = unfence(source, name) {
        for t in rewrite(&open, name) {
            push(t);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "parallel_walker_strided_for_loop.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AERO_SAMPLE: &str = r#"void func_802FD728(u8 *arg0) {
    s32 var_s3;
    void *temp_s0_4;
    void *temp_s0_5;
    u8 *var_s1;
    u8 *var_s2;

    var_s3 = 0;
    var_s2 = arg0;
    var_s1 = arg0 + 0x414;
    do {
        temp_s0_4 = M2C_FIELD(var_s2, M2C_UNK **, 0x5B4);
        M2C_FIELD(temp_s0_4, M2C_UNK (**)(void *, M2C_UNK), 0xAC)(M2C_FIELD(temp_s0_4, s16 *, 0xA8) + var_s2 + 0x414, 1);
        temp_s0_5 = M2C_FIELD(var_s2, M2C_UNK **, 0x5B4);
        M2C_FIELD(temp_s0_5, M2C_UNK (**)(void *, M2C_UNK), 0xB4)(M2C_FIELD(temp_s0_5, s16 *, 0xB0) + var_s2 + 0x414, 5);
        func_80318F88(var_s1, 10.5f);
        func_802AB22C(M2C_FIELD(arg0, s32 *, 0x14), var_s1);
        var_s2 += 848;
        var_s2 += 848;
        var_s1 += 0x6A0;
        var_s3 += 0x6A0;
    } while (var_s3 != 0x13E0);
}
"#;

    #[test]
    fn rewrites_parallel_walkers_and_merges_duplicate_load_temps() {
        let v = variants(&cs(AERO_SAMPLE), &cs("func_802FD728"));
        assert_eq!(v.len(), 2);
        let combined: String = v[0].1.iter().collect();
        assert!(
            combined.contains("for (var_s3 = 0; var_s3 < 3; var_s3++) {"),
            "{combined}"
        );
        assert!(
            combined.contains("M2C_FIELD((arg0 + var_s3 * 0x6A0), M2C_UNK **, 0x5B4)"),
            "{combined}"
        );
        assert!(
            combined.contains("func_80318F88(arg0 + 0x414 + var_s3 * 0x6A0, 10.5f)"),
            "{combined}"
        );
        assert!(!combined.contains("temp_s0_5"), "{combined}");
        assert!(!combined.contains("var_s2 += 848"), "{combined}");
        assert!(!combined.contains("while (var_s3 != 0x13E0)"), "{combined}");

        let loop_only: String = v[1].1.iter().collect();
        assert!(
            loop_only.contains("for (var_s3 = 0; var_s3 < 3; var_s3++) {"),
            "{loop_only}"
        );
        assert!(loop_only.contains("temp_s0_5"), "{loop_only}");
    }

    #[test]
    fn skips_mismatched_walker_stride() {
        let src = r#"void f(u8 *arg0) {
    s32 i;
    u8 *p;

    i = 0;
    p = arg0;
    do {
        g(p);
        p += 0x10;
        i += 0x20;
    } while (i != 0x60);
}
"#;
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn skips_walker_used_after_loop() {
        let src = r#"void f(u8 *arg0) {
    s32 i;
    u8 *p;

    i = 0;
    p = arg0;
    do {
        g(p);
        p += 0x20;
        i += 0x20;
    } while (i != 0x60);
    h(p);
}
"#;
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
