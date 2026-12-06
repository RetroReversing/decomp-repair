//! Rust-only repair: eliminate an m2c loop-carried counter shadow variable in a `for (;;)` loop.
//!
//! m2c often emits a second local holding the loop counter for the next iteration:
//!
//! ```c
//!     var_s1 = var_v0 = 0;
//! for (;;)
//! {
//!     ... var_v0 ...
//!     var_s1 += 1;
//!     if ((u32) (var_s1 & 0xFFFF) >= 4U) {
//!         return -1;
//!     }
//!     var_v0 = var_s1;
//!     continue;
//! break;
//! }
//! ```
//!
//! Keeping the redundant shadow `var_v0` forces extra `move $v0, $zero` and `move $v0, $s1`
//! instructions under KMC GCC 2.7.2. Replacing `var_v0` with `var_s1` (and optionally rewriting
//! the `for (;;)` into a plain counted `for` loop) eliminates those moves (465 -> 160 under
//! default `-O2`, 305 -> 0 under `-O2 -g` on a 48-instruction N64 slot-search function).
use super::integer_repair_support::{address_taken, edit, refs, view, Decl, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_shadow_counter_drop",
    families: &["loop_shadow_counter_drop"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_shadow_counter_drop";
const INT_TYPE: &str = r"(?:(?:unsigned|signed)\s+(?:char|short|int|long)|u8|s8|u16|s16|u32|s32|int|short|char|long)";

fn text(x: &[char]) -> String {
    x.iter().collect()
}

fn match_brace(clean: &[char], open: usize, limit: usize) -> Option<usize> {
    if open >= limit || clean[open] != '{' {
        return None;
    }
    let mut depth = 0i64;
    for i in open..limit {
        match clean[i] {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn stmt_starts_cleanly(clean: &[char], pos: usize) -> bool {
    let prefix = rstrip(slice(clean, 0, pos));
    matches!(prefix.last(), Some(';' | '{' | '}'))
}

fn line_span_start(clean: &[char], pos: usize) -> usize {
    let mut i = pos;
    while i > 0 && (clean[i - 1] == ' ' || clean[i - 1] == '\t') {
        i -= 1;
    }
    if i > 0 && clean[i - 1] == '\n' {
        i -= 1;
    }
    i
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }

    let decl_rx = re(&format!(r"\b(?P<ty>{INT_TYPE})\s+(?P<n>{IDENT})\s*;"));
    let mut locals: Vec<Decl> = vec![];
    for m in finditer(&decl_rx, clean, part.opening + 1, part.end) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        if !stmt_starts_cleanly(clean, start) {
            continue;
        }
        let d = Decl {
            start,
            end,
            type_span: (m[2].unwrap(), m[3].unwrap()),
            name_span: (m[4].unwrap(), m[5].unwrap()),
        };
        let n = d.name(&part).to_vec();
        let declared = re(&format!(r"\b{INT_TYPE}\s*\**\s*{}\s*(?=[;=,\[])", text(&escape(&n))))
            .find_all(part.body())
            .len();
        if declared == 1 && !address_taken(part.body(), &n) {
            locals.push(d);
        }
    }
    if locals.len() < 2 {
        return vec![];
    }

    let chain_for_rx = re(&format!(
        r"\b(?P<lhs1>{IDENT})\s*=\s*(?P<lhs2>{IDENT})\s*=\s*(?P<init>[^;]+?)\s*;\s*for\s*\(\s*;\s*;\s*\)\s*\{{"
    ));

    let mut out = vec![];
    for m in finditer(&chain_for_rx, clean, part.opening + 1, part.end) {
        let match_start = m[0].unwrap();
        let brace_open = m[1].unwrap() - 1;
        if !stmt_starts_cleanly(clean, match_start) {
            continue;
        }
        let Some(loop_end) = match_brace(clean, brace_open, part.end) else {
            continue;
        };
        let lhs1 = text(group(clean, &m, 1));
        let lhs2 = text(group(clean, &m, 2));
        let init_expr = text(group(clean, &m, 3)).trim().to_string();
        if lhs1 == lhs2 {
            continue;
        }

        let Some(d1) = locals.iter().find(|d| text(d.name(&part)) == lhs1) else {
            continue;
        };
        let Some(d2) = locals.iter().find(|d| text(d.name(&part)) == lhs2) else {
            continue;
        };
        if text(d1.type_(&part)).trim() != text(d2.type_(&part)).trim() {
            continue;
        }

        // Determine which of (lhs1, lhs2) is the shadow variable reassigned `shadow = counter;`
        // at the latch of the `for (;;)` loop.
        let mut chosen: Option<(&Decl, &Decl, usize, usize)> = None;
        for (counter_d, shadow_d) in [(d1, d2), (d2, d1)] {
            let cname = text(counter_d.name(&part));
            let sname = text(shadow_d.name(&part));
            let latch_rx = re(&format!(
                r"\b{}\s*=\s*{}\s*;",
                text(&escape(&cs(&sname))),
                text(&escape(&cs(&cname)))
            ));
            let latches = finditer(&latch_rx, clean, brace_open + 1, loop_end - 1);
            if latches.len() != 1 {
                continue;
            }
            let lstart = latches[0][0].unwrap();
            let lend = latches[0][1].unwrap();
            if !stmt_starts_cleanly(clean, lstart) {
                continue;
            }
            // Shadow must not be referenced outside [match_start, loop_end) or after the latch.
            let srefs = refs(&part, shadow_d);
            if srefs.iter().any(|&(s, e)| s < match_start || e > loop_end || s >= lend) {
                continue;
            }
            // Shadow must not be written anywhere else inside the loop besides the latch.
            let swrite_rx = re(&format!(
                r"\b{}\s*(?:[+\-*/%&|^]=|=[^=]|\+\+|--)",
                text(&escape(&cs(&sname)))
            ));
            let loop_writes = finditer(&swrite_rx, clean, brace_open + 1, loop_end - 1);
            if loop_writes.len() != 1 || loop_writes[0][0].unwrap() != lstart {
                continue;
            }
            // Shadow must be read at least once inside the loop before the latch.
            let body_reads: Vec<_> = srefs
                .iter()
                .copied()
                .filter(|&(s, e)| s > brace_open && e <= lstart)
                .collect();
            if body_reads.is_empty() {
                continue;
            }
            chosen = Some((counter_d, shadow_d, lstart, lend));
            break;
        }

        let Some((counter_d, shadow_d, latch_start, latch_end)) = chosen else {
            continue;
        };
        let cname = text(counter_d.name(&part));
        let sname = text(shadow_d.name(&part));
        let srefs = refs(&part, shadow_d);

        // Variant 1: drop the shadow variable in-place while keeping `for (;;)`.
        {
            let init_semi = m[0].unwrap()
                + text(slice(clean, m[0].unwrap(), brace_open))
                    .find(';')
                    .unwrap_or(0)
                + 1;
            let mut edits: Vec<(usize, usize, Vec<char>)> = vec![
                (line_span_start(clean, shadow_d.start), shadow_d.end, vec![]),
                (match_start, init_semi, cs(&format!("{cname} = {init_expr};"))),
                (line_span_start(clean, latch_start), latch_end, vec![]),
            ];
            for &(s, e) in &srefs {
                if s > brace_open && e <= latch_start {
                    edits.push((s, e, cs(&cname)));
                }
            }
            let cand = edit(source, &edits);
            if cand != source && !out.iter().any(|(_, c)| *c == cand) {
                out.push((cs(FAMILY), cand));
            }
        }

        // Variant 2: when the latch is preceded by `counter += 1; if ((u32)(counter & 0xFFFF) >= K) { return RET; }`
        // and followed only by `continue; break;`, rewrite into a plain `for (counter = INIT; counter < K; counter++)`.
        let tail_rx = re(&format!(
            r"\b{c}\s*(?:\+=\s*1|\+\+)\s*;\s*if\s*\(\s*(?:\(\s*(?:u32|u16|s32|int|unsigned\s+int)\s*\)\s*)?\(?\s*{c}(?:\s*&\s*0x[Ff]+)?\s*\)?\s*>=\s*(?P<bound>[0-9A-Za-zxXuU]+)\s*\)\s*\{{\s*return\s+(?P<ret>[^;]+?)\s*;\s*\}}\s*{s}\s*=\s*{c}\s*;\s*(?:continue\s*;\s*)?(?:break\s*;\s*)?$",
            c = text(&escape(&cs(&cname))),
            s = text(&escape(&cs(&sname))),
        ));
        let loop_inner = slice(clean, brace_open + 1, loop_end - 1);
        if let Some(tm) = tail_rx.search(loop_inner, 0) {
            let tail_abs_start = brace_open + 1 + tm[0].unwrap();
            let raw_bound = text(group(loop_inner, &tm, 1));
            let bound = raw_bound.trim_end_matches(|ch| ch == 'U' || ch == 'u');
            let ret_expr = text(group(loop_inner, &tm, 2)).trim().to_string();
            let s_word = re(&format!(r"\b{}\b", text(&escape(&cs(&sname)))));
            if s_word.search(&cs(&ret_expr), 0).is_some() {
                continue;
            }

            let mut body_edits: Vec<(usize, usize, Vec<char>)> = vec![
                (line_span_start(clean, shadow_d.start), shadow_d.end, vec![]),
                (
                    match_start,
                    brace_open + 1,
                    cs(&format!("for ({cname} = {init_expr}; {cname} < {bound}; {cname}++) {{")),
                ),
                (
                    line_span_start(clean, tail_abs_start),
                    loop_end,
                    cs(&format!("\n    }}\n    return {ret_expr};")),
                ),
            ];
            for &(s, e) in &srefs {
                if s > brace_open && e <= tail_abs_start {
                    body_edits.push((s, e, cs(&cname)));
                }
            }
            let cand = edit(source, &body_edits);
            if cand != source && !out.iter().any(|(_, c)| *c == cand) {
                out.push((cs(FAMILY), cand));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_shadow_counter_drop.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(x: &str) -> Vec<char> {
    super::fmt::text(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"s32 checkPoint(void *, void *, void *, s32);
void offsetPoint(void *, void *, void *);
s32 getLink(void *, s32);
extern u8 D_800C0D7C[];
s16 func_80123720(s32 arg0) {
    u8 sp10[0x10];
    u8 sp20[0x10];
    u16 var_s1;
    s32 temp_s3;
    u16 var_v0;
    void *temp_s0;

    temp_s3 = getLink(D_800C0D7C, 0x3E8) + 4;
    var_s1 = var_v0 = 0;
for (;;)
{
    temp_s0 = *(void **)((s8 *)(((var_v0 * 4) + temp_s3)) + 0x130);
    offsetPoint((void *)(arg0 + 0x68), (u8 *)temp_s0 + 0x14, sp20);
    if (checkPoint(sp20, *(void **)((s8 *)temp_s0 + 4), sp10, 1) & 0xFF) {
        return var_s1;
    }
    var_s1 += 1;
    if ((u32) (var_s1 & 0xFFFF) >= 4U) {
        return -1;
    }
    var_v0 = var_s1;
    continue;
break;
}
}
"#;

    #[test]
    fn drops_shadow_counter_and_rewrites_counted_for() {
        let res = variants(&cs(SRC), &cs("func_80123720"));
        let got: Vec<String> = res.iter().map(|(_, t)| text(t)).collect();
        assert!(
            got.iter().any(|t| !t.contains("var_v0") && t.contains("var_s1 = 0;") && t.contains("(var_s1 * 4)")),
            "expected in-place shadow drop, got: {got:?}"
        );
        assert!(
            got.iter().any(|t| !t.contains("var_v0") && t.contains("for (var_s1 = 0; var_s1 < 4; var_s1++)") && t.contains("return -1;")),
            "expected counted for-loop rewrite, got: {got:?}"
        );
    }

    #[test]
    fn leaves_shadow_read_after_loop_alone() {
        let src = SRC.replace("break;\n}\n}", "break;\n}\n    return var_v0;\n}");
        assert!(variants(&cs(&src), &cs("func_80123720")).is_empty());
    }
}
