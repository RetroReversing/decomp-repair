//! Rust-only repair: rewrite an m2c backward-`goto` loop with a byte-stepped counter, a walked
//! pointer cursor, and an early `return;` at the tail of a `void` function into a counted
//! `for (i = 0; i < N; i++)` loop using `break;`.
//!
//! Under IDO 7.1 `-O2`, an m2c `goto` loop with explicit `var_v1 += 4` and `var_a2 += 4` keeps
//! the right 16 instructions but allocates the cursor and limit in swapped registers (`$v0`/`$a2`
//! vs `$a2`/`$v0`, score 35). Converting the `goto` loop to a `for (i = 0; i < N; i++)` loop
//! while keeping `return;` causes IDO 7.1 to unroll the loop 4x (score 2870), so a stepwise
//! search never reaches `break_as_return`. Rewriting the `goto` loop, walked cursor, byte-stepped
//! counter, and early `return;` to `for (i = 0; i < N; i++)` + `break;` in one step suppresses
//! unrolling and lets IDO strength-reduce the loop into the exact target registers.
//!
//! Measured on an N64 game's 16-instruction slot-insertion routine (`ido-7.1 -O2 -mips2 -G 0
//! -non_shared -Xcpluscomm -Wab,-r4300_mul -woff 649,838,712`): both the saved best (score 35)
//! and the m2c draft went straight to 0 (byte-identical) in one child.

use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "goto_stride_loop_for_break";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 123,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LITERAL: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

fn parse_usize(text: &str) -> Option<usize> {
    let t = text.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        usize::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

fn ident_count(text: &str, ident: &str) -> usize {
    re(&format!(r"\b{ident}\b")).find_all(&cs(text)).len()
}

fn replace_ident(text: &str, from: &str, to: &str) -> String {
    let chars = cs(text);
    let pat = re(&format!(r"\b{from}\b"));
    let mut out = String::with_capacity(text.len());
    let mut pos = 0usize;
    for hit in finditer(&pat, &chars, 0, chars.len()) {
        let (s, e) = span(&hit, 0);
        out.extend(&chars[pos..s]);
        out.push_str(to);
        pos = e;
    }
    out.extend(&chars[pos..]);
    out
}

fn fresh_counter(body: &str) -> String {
    for cand in ["i", "idx", "k", "__idx"] {
        if ident_count(body, cand) == 0 {
            return cand.to_string();
        }
    }
    "__stride_i".to_string()
}

struct LineSpan {
    start: usize,
    end: usize,
    text: String,
}

fn split_lines(chars: &[char]) -> Vec<LineSpan> {
    let mut out = vec![];
    let mut start = 0usize;
    for (i, &c) in chars.iter().enumerate() {
        if c == '\n' {
            out.push(LineSpan {
                start,
                end: i + 1,
                text: chars[start..i].iter().collect(),
            });
            start = i + 1;
        }
    }
    if start < chars.len() {
        out.push(LineSpan {
            start,
            end: chars.len(),
            text: chars[start..].iter().collect(),
        });
    }
    out
}

struct GotoStrideMatch {
    start: usize,
    end: usize,
    indent: String,
    ptr: String,
    base: String,
    ctr: String,
    stride: usize,
    count: usize,
    inner_body: String,
}

fn parse_init_pair(init1: &str, init2: &str) -> Option<(String, String, String)> {
    let zero_re = re(&format!(r"^[ \t]*({IDENT})[ \t]*=[ \t]*0[ \t]*;[ \t]*$"));
    let ptr_re = re(&format!(
        r"^[ \t]*({IDENT})[ \t]*=[ \t]*(?:\([ \t]*(?:unsigned[ \t]+char|signed[ \t]+char|u8|s8|char|void)[ \t]*\*[ \t]*\)[ \t]*)?({IDENT})[ \t]*;[ \t]*$"
    ));
    let i1 = cs(init1);
    let i2 = cs(init2);
    if let (Some(z), Some(p)) = (zero_re.search(&i1, 0), ptr_re.search(&i2, 0)) {
        let ctr: String = group(&i1, &z, 1).iter().collect();
        let ptr: String = group(&i2, &p, 1).iter().collect();
        let base: String = group(&i2, &p, 2).iter().collect();
        if ctr != ptr && ptr != base {
            return Some((ptr, base, ctr));
        }
    }
    if let (Some(p), Some(z)) = (ptr_re.search(&i1, 0), zero_re.search(&i2, 0)) {
        let ptr: String = group(&i1, &p, 1).iter().collect();
        let base: String = group(&i1, &p, 2).iter().collect();
        let ctr: String = group(&i2, &z, 1).iter().collect();
        if ctr != ptr && ptr != base {
            return Some((ptr, base, ctr));
        }
    }
    None
}

fn parse_ptr_step(line: &str, ptr: &str) -> Option<usize> {
    let line_cs = cs(line);
    let plus_eq = re(&format!(r"^[ \t]*{ptr}[ \t]*\+=[ \t]*({LITERAL})[ \t]*;[ \t]*$"));
    if let Some(m) = plus_eq.search(&line_cs, 0) {
        let s: String = group(&line_cs, &m, 1).iter().collect();
        return parse_usize(&s);
    }
    let cast_add = re(&format!(
        r"^[ \t]*{ptr}[ \t]*=[ \t]*(?:\([ \t]*(?:unsigned[ \t]+char|signed[ \t]+char|u8|s8|char)[ \t]*\*[ \t]*\)[ \t]*)?{ptr}[ \t]*\+[ \t]*({LITERAL})[ \t]*;[ \t]*$"
    ));
    if let Some(m) = cast_add.search(&line_cs, 0) {
        let s: String = group(&line_cs, &m, 1).iter().collect();
        return parse_usize(&s);
    }
    None
}

fn find_goto_stride_loop(body: &[char]) -> Option<GotoStrideMatch> {
    let lines = split_lines(body);
    let mut last = lines.len();
    while last > 0 && lines[last - 1].text.trim().is_empty() {
        last -= 1;
    }
    if last > 0 && lines[last - 1].text.trim() == "}" {
        last -= 1;
        while last > 0 && lines[last - 1].text.trim().is_empty() {
            last -= 1;
        }
    }
    if last < 5 {
        return None;
    }

    let label_re = re(&format!(r"^[ \t]*({IDENT})[ \t]*:[ \t]*$"));
    let body_str: String = body.iter().collect();

    for k in 2..last {
        let line_cs = cs(&lines[k].text);
        let Some(lm) = label_re.search(&line_cs, 0) else {
            continue;
        };
        let label: String = group(&line_cs, &lm, 1).iter().collect();
        if label == "default" || ident_count(&body_str, &label) != 2 {
            continue;
        }
        let Some((ptr, base, ctr)) = parse_init_pair(&lines[k - 2].text, &lines[k - 1].text) else {
            continue;
        };

        let indent: String = lines[k - 2]
            .text
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();

        // Match tail exit form at the end of the function body (`lines[..last]`).
        let goto_re = re(&format!(r"^[ \t]*goto[ \t]+{label}[ \t]*;[ \t]*$"));
        let ret_line_re = re(r"^[ \t]*return[ \t]*;[ \t]*$");
        let close_brace_re = re(r"^[ \t]*\}[ \t]*$");
        let if_eq_re = re(&format!(
            r"^[ \t]*if[ \t]*\([ \t]*{ctr}[ \t]*==[ \t]*({LITERAL})[ \t]*\)[ \t]*\{{[ \t]*$"
        ));
        let if_ne_brace_re = re(&format!(
            r"^[ \t]*if[ \t]*\([ \t]*{ctr}[ \t]*!=[ \t]*({LITERAL})[ \t]*\)[ \t]*\{{[ \t]*$"
        ));
        let if_ne_inline_re = re(&format!(
            r"^[ \t]*if[ \t]*\([ \t]*{ctr}[ \t]*!=[ \t]*({LITERAL})[ \t]*\)[ \t]*goto[ \t]+{label}[ \t]*;[ \t]*$"
        ));

        let (ptr_step_idx, limit_str) = if last >= k + 5
            && goto_re.search(&cs(&lines[last - 1].text), 0).is_some()
            && close_brace_re.search(&cs(&lines[last - 2].text), 0).is_some()
            && ret_line_re.search(&cs(&lines[last - 3].text), 0).is_some()
        {
            let lcs = cs(&lines[last - 4].text);
            let Some(m) = if_eq_re.search(&lcs, 0) else {
                continue;
            };
            (last - 5, group(&lcs, &m, 1).iter().collect::<String>())
        } else if last >= k + 4
            && close_brace_re.search(&cs(&lines[last - 1].text), 0).is_some()
            && goto_re.search(&cs(&lines[last - 2].text), 0).is_some()
        {
            let lcs = cs(&lines[last - 3].text);
            let Some(m) = if_ne_brace_re.search(&lcs, 0) else {
                continue;
            };
            (last - 4, group(&lcs, &m, 1).iter().collect::<String>())
        } else if last >= k + 2 {
            let lcs = cs(&lines[last - 1].text);
            let Some(m) = if_ne_inline_re.search(&lcs, 0) else {
                continue;
            };
            (last - 2, group(&lcs, &m, 1).iter().collect::<String>())
        } else {
            continue;
        };

        if ptr_step_idx <= k {
            continue;
        }
        let Some(stride) = parse_ptr_step(&lines[ptr_step_idx].text, &ptr) else {
            continue;
        };
        let Some(limit) = parse_usize(&limit_str) else {
            continue;
        };
        if stride == 0 || limit % stride != 0 {
            continue;
        }
        let count = limit / stride;
        if count < 2 {
            continue;
        }

        // Find and remove the single `<ctr> += <stride>;` line inside `lines[k+1..ptr_step_idx]`.
        let ctr_step_re = re(&format!(r"^[ \t]*{ctr}[ \t]*\+=[ \t]*({LITERAL})[ \t]*;[ \t]*$"));
        let mut ctr_step_line: Option<usize> = None;
        let mut bad_ctr_step = false;
        for idx in (k + 1)..ptr_step_idx {
            let lcs = cs(&lines[idx].text);
            if let Some(m) = ctr_step_re.search(&lcs, 0) {
                let s: String = group(&lcs, &m, 1).iter().collect();
                if ctr_step_line.is_some() || parse_usize(&s) != Some(stride) {
                    bad_ctr_step = true;
                    break;
                }
                ctr_step_line = Some(idx);
            }
        }
        if bad_ctr_step {
            continue;
        }
        let Some(ctr_idx) = ctr_step_line else {
            continue;
        };

        let mut inner_lines = Vec::new();
        for idx in (k + 1)..ptr_step_idx {
            if idx != ctr_idx {
                inner_lines.push(lines[idx].text.as_str());
            }
        }
        let inner_body = inner_lines.join("\n");

        if ident_count(&inner_body, &ctr) != 0 {
            continue;
        }
        let inner_cs = cs(&inner_body);
        if re(r"\breturn[ \t]*;").search(&inner_cs, 0).is_none() {
            continue;
        }
        if re(r"\b(?:for|while|do|switch)\b").search(&inner_cs, 0).is_some() {
            continue;
        }

        return Some(GotoStrideMatch {
            start: lines[k - 2].start,
            end: lines[last - 1].end,
            indent,
            ptr,
            base,
            ctr,
            stride,
            count,
            inner_body,
        });
    }
    None
}

fn replace_void_returns_with_break(text: &str) -> String {
    let chars = cs(text);
    let pat = re(r"\breturn[ \t]*;");
    let mut out = String::with_capacity(text.len());
    let mut pos = 0usize;
    for hit in finditer(&pat, &chars, 0, chars.len()) {
        let (s, e) = span(&hit, 0);
        out.extend(&chars[pos..s]);
        out.push_str("break;");
        pos = e;
    }
    out.extend(&chars[pos..]);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let Some(gm) = find_goto_stride_loop(body) else {
        return vec![];
    };

    // Locate local declarations of `ptr` and `ctr` before the loop.
    let ptr_decl_re = re_m(&format!(
        r"^([ \t]*)[A-Za-z_][A-Za-z0-9_ \t*]*\b{}[ \t]*;[ \t]*\n",
        gm.ptr
    ));
    let ctr_decl_re = re_m(&format!(
        r"^([ \t]*)[A-Za-z_][A-Za-z0-9_ \t*]*\b{}[ \t]*;[ \t]*\n",
        gm.ctr
    ));
    let Some(ptr_decl) = ptr_decl_re.search(body, 0) else {
        return vec![];
    };
    let Some(ctr_decl) = ctr_decl_re.search(body, 0) else {
        return vec![];
    };
    let (pds, pde) = span(&ptr_decl, 0);
    let (cds, cde) = span(&ctr_decl, 0);
    if pde > gm.start || cde > gm.start {
        return vec![];
    }

    // Verify neither `ptr` nor `ctr` appears outside its declaration and the loop.
    let mut remove_spans = vec![(pds, pde), (cds, cde)];
    remove_spans.sort_by_key(|&(s, _)| s);
    let outside = {
        let mut tmp = String::new();
        let mut pos = 0usize;
        for &(s, e) in &remove_spans {
            tmp.extend(&body[pos..s]);
            pos = e;
        }
        tmp.extend(&body[pos..gm.start]);
        tmp.extend(&body[gm.end..]);
        tmp
    };
    if ident_count(&outside, &gm.ptr) != 0 || ident_count(&outside, &gm.ctr) != 0 {
        return vec![];
    }

    let body_str: String = body.iter().collect();
    let idx = fresh_counter(&body_str);
    let decl_indent: String = group(body, &ctr_decl, 1).iter().collect();

    let ptr_expr = if gm.stride == 1 {
        format!("((s8 *){} + {})", gm.base, idx)
    } else {
        format!("((s8 *){} + {} * {})", gm.base, idx, gm.stride)
    };
    let replaced_ptr = replace_ident(&gm.inner_body, &gm.ptr, &ptr_expr);
    let replaced_body = replace_void_returns_with_break(&replaced_ptr);

    let indented_inner: String = replaced_body
        .lines()
        .map(|l| {
            if l.trim().is_empty() {
                String::new()
            } else {
                format!("    {l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");

    let for_loop = format!(
        "{indent}for ({idx} = 0; {idx} < {count}; {idx}++) {{\n{inner}\n{indent}}}\n",
        indent = gm.indent,
        idx = idx,
        count = gm.count,
        inner = indented_inner,
    );

    let mut new_body = String::with_capacity(body.len() + 64);
    let mut edits: Vec<(usize, usize, String)> = vec![
        (remove_spans[0].0, remove_spans[0].1, format!("{decl_indent}s32 {idx};\n")),
        (remove_spans[1].0, remove_spans[1].1, String::new()),
        (gm.start, gm.end, for_loop),
    ];
    edits.sort_by_key(|(s, _, _)| *s);
    let mut pos = 0usize;
    for (s, e, rep) in edits {
        if s < pos {
            return vec![];
        }
        new_body.extend(&body[pos..s]);
        new_body.push_str(&rep);
        pos = e;
    }
    new_body.extend(&body[pos..]);

    let prefix: String = source[..part.opening + 1].iter().collect();
    let suffix: String = source[part.end.saturating_sub(1)..].iter().collect();
    let result = format!("{prefix}{new_body}{suffix}");
    vec![(cs(FAMILY), cs(&result))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_stride_loop_for_break.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED_BEST_SRC: &str = "\
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))

void func_test(void *arg0, s32 arg1) {
    s32 var_v1;
    void *var_a2;

    var_a2 = arg0;
    var_v1 = 0;
loop_1:
    var_v1 += 4;
    if (M2C_FIELD(var_a2, s32 *, 0x7050) == 0) {
        M2C_FIELD(var_a2, s32 *, 0x7050) = arg1;
        M2C_FIELD(arg0, u8 *, 0x70F0) = (u8) (M2C_FIELD(arg0, u8 *, 0x70F0) + 1);
        return;
    }
    var_a2 = (unsigned char *) var_a2 + 4;
    if (var_v1 == 0xA0) {
        return;
    }
    goto loop_1;
}
";

    const DRAFT_SRC: &str = "\
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))

void func_draft(void *arg0, s32 arg1) {
    s32 var_v1;
    u8 *var_a2;

    var_v1 = 0;
    var_a2 = arg0;
loop_1:
    var_v1 += 4;
    if (M2C_FIELD(var_a2, s32 *, 0x7050) == 0) {
        M2C_FIELD(var_a2, s32 *, 0x7050) = arg1;
        return;
    }
    var_a2 += 4;
    if (var_v1 != 0xA0) {
        goto loop_1;
    }
}
";

    #[test]
    fn rewrites_saved_best_to_for_break() {
        let v = variants(&cs(SAVED_BEST_SRC), &cs("func_test"));
        assert_eq!(v.len(), 1);
        let text: String = v[0].1.iter().collect();
        assert!(text.contains("s32 i;\n"), "missing s32 i: {text}");
        assert!(text.contains("for (i = 0; i < 40; i++) {"), "missing for loop: {text}");
        assert!(text.contains("M2C_FIELD(((s8 *)arg0 + i * 4), s32 *, 0x7050) == 0"), "missing indexed read: {text}");
        assert!(text.contains("break;"), "missing break: {text}");
        assert!(!text.contains("return;"), "return still present: {text}");
        assert!(!text.contains("var_v1"), "var_v1 still present: {text}");
        assert!(!text.contains("var_a2"), "var_a2 still present: {text}");
        assert!(!text.contains("loop_1"), "loop_1 still present: {text}");
    }

    #[test]
    fn rewrites_draft_with_ne_goto_and_reversed_inits() {
        let v = variants(&cs(DRAFT_SRC), &cs("func_draft"));
        assert_eq!(v.len(), 1);
        let text: String = v[0].1.iter().collect();
        assert!(text.contains("for (i = 0; i < 40; i++) {"), "missing for loop: {text}");
        assert!(text.contains("break;"), "missing break: {text}");
        assert!(!text.contains("return;"), "return still present: {text}");
    }

    #[test]
    fn declines_when_limit_not_divisible_by_stride() {
        let bad = SAVED_BEST_SRC.replace("0xA0", "0xA2");
        assert!(variants(&cs(&bad), &cs("func_test")).is_empty());
    }

    #[test]
    fn declines_when_nested_loop_present() {
        let nested = SAVED_BEST_SRC.replace("return;\n    }", "while (arg1) { arg1--; }\n        return;\n    }");
        assert!(variants(&cs(&nested), &cs("func_test")).is_empty());
    }
}
