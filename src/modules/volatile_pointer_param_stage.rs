//! Rust-only repair: qualify a MIPS register pointer parameter (`$a0..$a3`) as `T * volatile p`
//! so IDO 7.1 keeps it in its parameter stack home instead of allocating a saved register, and
//! stage a non-volatile local `T *__vol_p = p;` before a multi-use statement or adjacent
//! load-and-call pair (e.g. a C++ vtable dispatch) so that site reloads `p` once while reserving
//! the local's stack slot.
//!
//! When a saved candidate also carries an unreferenced dummy parameter in slots 0..3 that shifted
//! `p` out of `$a3` (along with dead `p_in = 0;` entry relay or single-statement `do { ... }
//! while (0);` scaffolding), a combined child strips that scaffolding and applies the rewrite
//! together.
//!
//! ```text
//! s32 f(u8 *arg0, s32 arg1, s32 arg2, u8 *arg3) {
//!     void *sp4C;
//!     ...
//!     sp4C = *(void **)(arg3 + 0x1A0);
//!     ((void (*)(void *, s32, void *))(*(s32 *)((s8 *)sp4C + 0xB4)))((s8 *)arg3 + *(s16 *)((s8 *)sp4C + 0xB0), 4, arg3);
//!     setObjectPosition(arg3, -2000.0f, 0.0f, 600.0f);
//!     setObjectAngle(arg3, 270.0f);
//! }
//!   ->
//! s32 f(u8 *arg0, s32 arg1, s32 arg2, u8 * volatile arg3) {
//!     void *sp4C;
//!     u8 *__vol_arg3;
//!     ...
//!     __vol_arg3 = arg3;
//!     sp4C = *(void **)(__vol_arg3 + 0x1A0);
//!     ((void (*)(void *, s32, void *))(*(s32 *)((s8 *)sp4C + 0xB4)))((s8 *)__vol_arg3 + *(s16 *)((s8 *)sp4C + 0xB0), 4, __vol_arg3);
//!     setObjectPosition(arg3, -2000.0f, 0.0f, 600.0f);
//!     setObjectAngle(arg3, 270.0f);
//! }
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2`, `func_80303EEC` in Aero Fighters Assault, 520 -> 0 and
//! clean 4-arg 1185 -> 0):
//! Under IDO 7.1 `-O2`, a plain `$a3` pointer parameter used after several calls is copied into a
//! callee-saved register (`$s1`). Qualifying it as `u8 * volatile arg3` keeps it in its caller
//! home `0x64($sp)` with no `$s1` save, matching the `lw $a0, 0x64($sp)` reloads at later calls.
//! Staging `u8 *__vol_arg3 = arg3;` before the 3-use vtable dispatch collapses its three volatile
//! reloads into one `lw $a2, 0x64($sp)` and adds the 4-byte local slot that aligns the frame to
//! `0x58` with `sp4C` at `0x4C($sp)`.

use super::aero_text::text;
use super::arm_flow_kit::{matching, units};
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "volatile_pointer_param_stage",
    families: &["volatile_pointer_param_stage"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "volatile_pointer_param_stage";
const MAX_VARIANTS: usize = 6;

type Edit = (usize, usize, Vec<char>);

fn is_id(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn hits(clean: &[char], name: &str, from: usize, to: usize) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    let mut out = vec![];
    let mut i = from;
    while i + n.len() <= to {
        if clean[i..i + n.len()] == n[..]
            && (i == 0 || !is_id(clean[i - 1]))
            && (i + n.len() >= clean.len() || !is_id(clean[i + n.len()]))
        {
            let mut p = i;
            while p > 0 && clean[p - 1] == ' ' {
                p -= 1;
            }
            let member = p > 0
                && (clean[p - 1] == '.' || (clean[p - 1] == '>' && p > 1 && clean[p - 2] == '-'));
            if !member {
                out.push(i);
            }
            i += n.len();
        } else {
            i += 1;
        }
    }
    out
}

fn has_addr_of(clean: &[char], name: &str, from: usize, to: usize) -> bool {
    for pos in hits(clean, name, from, to) {
        let mut k = pos;
        while k > from && clean[k - 1].is_whitespace() {
            k -= 1;
        }
        if k > from && clean[k - 1] == '&' && (k < from + 2 || clean[k - 2] != '&') {
            return true;
        }
    }
    false
}

fn is_written(clean: &[char], name: &str, from: usize, to: usize) -> bool {
    let nlen = name.chars().count();
    for pos in hits(clean, name, from, to) {
        let mut j = pos + nlen;
        while j < to && clean[j].is_whitespace() {
            j += 1;
        }
        if j < to {
            if clean[j] == '=' && (j + 1 >= to || clean[j + 1] != '=') {
                return true;
            }
            if j + 1 < to
                && ((clean[j] == '+' && clean[j + 1] == '+')
                    || (clean[j] == '-' && clean[j + 1] == '-')
                    || (matches!(clean[j], '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^')
                        && clean[j + 1] == '='))
            {
                return true;
            }
        }
        let mut k = pos;
        while k > from && clean[k - 1].is_whitespace() {
            k -= 1;
        }
        if k >= from + 2
            && ((clean[k - 2] == '+' && clean[k - 1] == '+')
                || (clean[k - 2] == '-' && clean[k - 1] == '-'))
        {
            return true;
        }
    }
    false
}

#[derive(Clone)]
struct ParamInfo {
    index: usize,
    start: usize,
    end: usize,
    /// Span of the entire item including adjacent comma for deletion.
    del_start: usize,
    del_end: usize,
    raw: String,
    name: String,
    /// Non-empty when this parameter is a plain non-volatile pointer `T *name`.
    ptr_base: Option<String>,
}

fn parse_params(clean: &[char], part: &View) -> Option<Vec<ParamInfo>> {
    let sig = &clean[..part.opening];
    let mut depth = 0i32;
    let mut open = None;
    let mut close = None;
    for i in (0..sig.len()).rev() {
        match sig[i] {
            ')' => {
                if depth == 0 {
                    close = Some(i);
                }
                depth += 1;
            }
            '(' => {
                depth -= 1;
                if depth == 0 {
                    open = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let (open, close) = (open?, close?);
    let inner = text(clean, open + 1, close);
    if inner.trim().is_empty() || inner.trim() == "void" {
        return None;
    }

    let mut spans = vec![];
    let mut cur = open + 1;
    let mut pdepth = 0i32;
    for i in (open + 1)..close {
        match clean[i] {
            '(' | '[' => pdepth += 1,
            ')' | ']' => pdepth -= 1,
            ',' if pdepth == 0 => {
                spans.push((cur, i));
                cur = i + 1;
            }
            _ => {}
        }
    }
    spans.push((cur, close));

    let mut out = vec![];
    for (idx, &(s, e)) in spans.iter().enumerate() {
        let raw = text(clean, s, e);
        if raw.contains("...") || raw.contains('(') {
            return None;
        }
        let trimmed = raw.trim();
        let name_rev: String = trimmed.chars().rev().take_while(|&c| is_id(c)).collect();
        if name_rev.is_empty() {
            continue;
        }
        let name: String = name_rev.chars().rev().collect();
        let prefix = trimmed[..trimmed.len() - name.len()].trim();
        if prefix.is_empty() {
            continue;
        }
        let ptr_base = if !prefix.contains("volatile") && prefix.ends_with('*') {
            Some(prefix.to_string())
        } else {
            None
        };
        let (del_start, del_end) = if idx + 1 < spans.len() {
            (s, spans[idx + 1].0)
        } else if idx > 0 {
            (spans[idx - 1].1, e)
        } else {
            (s, e)
        };
        out.push(ParamInfo {
            index: idx,
            start: s,
            end: e,
            del_start,
            del_end,
            raw,
            name,
            ptr_base,
        });
    }
    Some(out)
}

fn fresh_name(clean: &[char], part: &View, base: &str) -> String {
    let cand = format!("__vol_{base}");
    if hits(clean, &cand, 0, part.end).is_empty() {
        return cand;
    }
    for n in 1..16 {
        let c = format!("__vol_{base}_{n}");
        if hits(clean, &c, 0, part.end).is_empty() {
            return c;
        }
    }
    format!("__vol_{base}_tmp")
}

/// Find the insertion point (after leading local declarations) and indent in the function body.
fn decl_insert_point(source: &[char], clean: &[char], body_start: usize, body_end: usize) -> (usize, String) {
    let mut pos = body_start;
    if pos < body_end && source[pos] == '\n' {
        pos += 1;
    }
    let decl_rx = re_m(
        r"^[ \t]*(?:register\s+|const\s+|volatile\s+|static\s+|unsigned\s+|signed\s+|struct\s+|union\s+|enum\s+)*[A-Za-z_]\w*(?:\s*\*+|\s+[A-Za-z_]\w*)*\s*\*?\s*[A-Za-z_]\w*(?:\s*\[[^\]]*\])*[ \t]*;[ \t]*\n?",
    );
    let mut last_end = pos;
    let mut indent = "    ".to_string();
    let mut cur = pos;
    while cur < body_end {
        // Skip blank lines between declarations.
        if source[cur] == '\n' {
            cur += 1;
            continue;
        }
        if let Some(m) = decl_rx.match_at(clean, cur) {
            let line = text(source, m[0].unwrap(), m[1].unwrap());
            let trimmed = line.trim();
            if trimmed.starts_with("return ")
                || trimmed.starts_with("return;")
                || trimmed.starts_with("goto ")
                || trimmed.contains('=')
                || trimmed.contains('(')
            {
                break;
            }
            let ind: String = line.chars().take_while(|&c| c == ' ' || c == '\t').collect();
            if !ind.is_empty() {
                indent = ind;
            }
            last_end = m[1].unwrap();
            cur = last_end;
        } else {
            break;
        }
    }
    (last_end, indent)
}

fn line_indent(source: &[char], offset: usize) -> String {
    let mut ls = offset;
    while ls > 0 && source[ls - 1] != '\n' {
        ls -= 1;
    }
    source[ls..offset]
        .iter()
        .take_while(|&&c| c == ' ' || c == '\t')
        .collect()
}

/// Strip scaffolding that blocks volatile-pointer-param staging on saved bests:
/// 1) An unused parameter in slots 0..=3 when there is a 5th pointer parameter (slot 4).
/// 2) A dead entry parameter relay `T x; ... x = x_in; x_in = 0;` where `x_in` is never read again.
/// 3) Single-statement `do { stmt; } while (0);` wrappers.
fn strip_entry_scaffolding(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let params = parse_params(&part.clean, &part)?;
    let body_start = part.opening + 1;
    let body_end = matching(&part.clean, part.opening)?;

    // Require a 5th parameter (slot 4) that is a plain pointer AND an unused param in slots 0..=3.
    let fifth_is_ptr = params.get(4).and_then(|p| p.ptr_base.as_ref()).is_some();
    if !fifth_is_ptr {
        return None;
    }
    let unused_idx = params
        .iter()
        .take(4)
        .rposition(|p| hits(&part.clean, &p.name, body_start, body_end).is_empty())?;

    let mut edits: Vec<Edit> = vec![];
    let up = &params[unused_idx];
    edits.push((up.del_start, up.del_end, vec![]));

    // Check for dead entry parameter relay: `arg0_in` -> `arg0` with `arg0 = arg0_in; arg0_in = 0;`.
    for p in &params {
        if p.index == unused_idx {
            continue;
        }
        let copy_rx = re_m(&format!(
            r"^[ \t]*([A-Za-z_]\w*)[ \t]*=[ \t]*{}[ \t]*;[ \t]*\n?",
            p.name
        ));
        let zero_rx = re_m(&format!(r"^[ \t]*{}[ \t]*=[ \t]*0[ \t]*;[ \t]*\n?", p.name));
        let copies = finditer(&copy_rx, &part.clean, body_start, body_end);
        let zeros = finditer(&zero_rx, &part.clean, body_start, body_end);
        if copies.len() == 1 && zeros.len() == 1 {
            let cm = &copies[0];
            let zm = &zeros[0];
            let local = text(&part.clean, cm[2].unwrap(), cm[3].unwrap());
            let all_p_hits = hits(&part.clean, &p.name, body_start, body_end);
            // Parameter only appears in the copy and the zero reset.
            if all_p_hits.len() == 2 && cm[1].unwrap() <= zm[0].unwrap() {
                let decl_rx = re_m(&format!(
                    r"^[ \t]*[^\n;]*\b{}[ \t]*;[ \t]*\n?",
                    local
                ));
                let decls = finditer(&decl_rx, &part.clean, body_start, cm[0].unwrap());
                if decls.len() == 1 {
                    // Rename parameter from p.name to local.
                    let param_hits = hits(&part.clean, &p.name, p.start, p.end);
                    if param_hits.len() == 1 {
                        let ph = param_hits[0];
                        edits.push((ph, ph + p.name.chars().count(), cs(&local)));
                        edits.push((decls[0][0].unwrap(), decls[0][1].unwrap(), vec![]));
                        edits.push((cm[0].unwrap(), cm[1].unwrap(), vec![]));
                        edits.push((zm[0].unwrap(), zm[1].unwrap(), vec![]));
                    }
                }
            }
        }
    }

    // Unwrap single-statement `do { stmt; } while (0);`.
    let dowhile_rx = re(r"do\s*\{\s*([^{};]+;)\s*\}\s*while\s*\(\s*0\s*\)\s*;");
    for m in finditer(&dowhile_rx, &part.clean, body_start, body_end) {
        let inner = text(source, m[2].unwrap(), m[3].unwrap());
        edits.push((m[0].unwrap(), m[1].unwrap(), cs(&inner)));
    }

    // Ensure no overlapping edits.
    edits.sort_by_key(|e| (e.0, e.1));
    for w in edits.windows(2) {
        if w[0].1 > w[1].0 {
            return None;
        }
    }
    Some(edit(source, &edits))
}

fn generate_for_source(source: &[char], name: &[char], out: &mut Vec<(Vec<char>, Vec<char>)>) {
    let Some(part) = view(source, name) else {
        return;
    };
    let Some(params) = parse_params(&part.clean, &part) else {
        return;
    };
    let body_start = part.opening + 1;
    let Some(body_end) = matching(&part.clean, part.opening) else {
        return;
    };
    let Some(stmts) = units(&part.clean, body_start, body_end) else {
        return;
    };
    if stmts.len() < 2 {
        return;
    }

    let (decl_pos, decl_ind) = decl_insert_point(source, &part.clean, body_start, body_end);

    for p in params.iter().take(4) {
        let Some(ref ptr_base) = p.ptr_base else {
            continue;
        };
        if has_addr_of(&part.clean, &p.name, body_start, body_end)
            || is_written(&part.clean, &p.name, body_start, body_end)
        {
            continue;
        }
        let all_hits = hits(&part.clean, &p.name, body_start, body_end);
        if all_hits.len() < 3 {
            continue;
        }

        // Count how many statements reference `p`.
        let stmt_hit_counts: Vec<usize> = stmts
            .iter()
            .map(|&(s, e)| hits(&part.clean, &p.name, s, e).len())
            .collect();
        let stmts_using_p = stmt_hit_counts.iter().filter(|&&c| c > 0).count();
        if stmts_using_p < 2 {
            continue;
        }

        // Find candidate multi-use spans:
        // (a) A 2-statement pair where stmt[i] assigns `tmp_v = ...p...;` and stmt[i+1] uses both `tmp_v` and `p`
        //     with total uses of `p` >= 2 across the pair (classic C++ vtable lookup + indirect call).
        // (b) A single statement that uses `p` >= 2 times.
        let mut spans: Vec<(usize, usize)> = vec![];
        for i in 0..stmts.len() {
            if i + 1 < stmts.len() && stmt_hit_counts[i] >= 1 && stmt_hit_counts[i + 1] >= 1 {
                let s0 = text(&part.clean, stmts[i].0, stmts[i].1);
                let s0t = s0.trim_start();
                let lhs: String = s0t.chars().take_while(|&c| is_id(c)).collect();
                let rest = s0t[lhs.len()..].trim_start();
                if !lhs.is_empty() && rest.starts_with('=') && !rest.starts_with("==") {
                    if !hits(&part.clean, &lhs, stmts[i + 1].0, stmts[i + 1].1).is_empty()
                        && stmt_hit_counts[i] + stmt_hit_counts[i + 1] >= 2
                    {
                        spans.push((stmts[i].0, stmts[i + 1].1));
                    }
                }
            }
            if stmt_hit_counts[i] >= 2 {
                spans.push(stmts[i]);
            }
        }
        if spans.is_empty() {
            continue;
        }

        let tmp = fresh_name(&part.clean, &part, &p.name);
        let leading_ws: String = p.raw.chars().take_while(|c| c.is_whitespace()).collect();
        let vol_param = format!("{leading_ws}{ptr_base} volatile {}", p.name);

        for (span_start, span_end) in spans {
            if out.len() >= MAX_VARIANTS {
                return;
            }
            // Must leave at least one direct use of `p` outside the staged span, otherwise
            // `volatile` has no remaining reload benefit.
            let span_hits = hits(&part.clean, &p.name, span_start, span_end);
            if span_hits.len() >= all_hits.len() {
                continue;
            }
            let stmt_ind = line_indent(source, span_start);
            let mut edits: Vec<Edit> = vec![
                (p.start, p.end, cs(&vol_param)),
                (
                    decl_pos,
                    decl_pos,
                    cs(&format!("{decl_ind}{ptr_base}{tmp};\n")),
                ),
                (
                    span_start,
                    span_start,
                    cs(&format!("{tmp} = {};\n{stmt_ind}", p.name)),
                ),
            ];
            let plen = p.name.chars().count();
            for h in span_hits {
                edits.push((h, h + plen, cs(&tmp)));
            }
            edits.sort_by_key(|e| (e.0, e.1));
            let cand = edit(source, &edits);
            if !out.iter().any(|(_, c)| *c == cand) {
                out.push((cs(FAMILY), cand));
            }
        }
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out = vec![];
    // 1. Direct rewrite on the source as given.
    generate_for_source(source, name, &mut out);
    // 2. If entry scaffolding (unused dummy param shifting 5th ptr param out of $a3, dead entry
    //    reset, do-while wrapper) is present, strip it and stage in one combined child.
    if let Some(cleaned) = strip_entry_scaffolding(source, name) {
        generate_for_source(&cleaned, name, &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_pointer_param_stage.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, func: &str) -> Vec<String> {
        variants(&cs(src), &cs(func))
            .iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn stages_vtable_dispatch_for_clean_four_arg_function() {
        let src = "\
s32 func_80303EEC(u8 *arg0, s32 arg1, s32 arg2, u8 *arg3) {
    void *sp4C;

    sp4C = arg0 + 0x70;
    func_80315DDC(sp4C);
    sp4C = *(void **)(arg3 + 0x1A0);
    ((void (*)(void *, s32, void *))(*(s32 *)((s8 *)sp4C + 0xB4)))((s8 *)arg3 + *(s16 *)((s8 *)sp4C + 0xB0), 4, arg3);
    setObjectPosition(arg3, -2000.0f, 0.0f, 600.0f);
    setObjectAngle(arg3, 270.0f);
    return 1;
}
";
        let got = run(src, "func_80303EEC");
        assert!(!got.is_empty(), "expected at least one variant");
        let first = &got[0];
        assert!(
            first.contains("s32 func_80303EEC(u8 *arg0, s32 arg1, s32 arg2, u8 * volatile arg3)"),
            "{first}"
        );
        assert!(first.contains("u8 *__vol_arg3;"), "{first}");
        assert!(first.contains("__vol_arg3 = arg3;"), "{first}");
        assert!(first.contains("*(void **)(__vol_arg3 + 0x1A0)"), "{first}");
        assert!(first.contains("setObjectPosition(arg3,"), "{first}");
        assert!(first.contains("setObjectAngle(arg3,"), "{first}");
    }

    #[test]
    fn strips_unused_dummy_param_and_entry_scaffolding_then_stages() {
        let src = "\
s32 func_80303EEC(u8 *arg0_in, s32 arg1, s32 arg2, f32 unused_parameter, u8 *arg3) {
  u8 * arg0;
    void *sp4C;
  arg0 = arg0_in;
  arg0_in = 0;

    sp4C = arg0 + 0x70;
    do { func_80315DDC(sp4C); } while (0);
    sp4C = *(void **)(arg3 + 0x1A0);
    ((void (*)(void *, s32, void *))(*(s32 *)((s8 *)sp4C + 0xB4)))((s8 *)arg3 + *(s16 *)((s8 *)sp4C + 0xB0), 4, arg3);
    setObjectPosition(arg3, -2000.0f, 0.0f, 600.0f);
    setObjectAngle(arg3, 270.0f);
    return 1;
}
";
        let got = run(src, "func_80303EEC");
        assert!(!got.is_empty(), "expected combined variant");
        let first = &got[0];
        assert!(
            first.contains("s32 func_80303EEC(u8 *arg0, s32 arg1, s32 arg2, u8 * volatile arg3)"),
            "{first}"
        );
        assert!(!first.contains("unused_parameter"), "{first}");
        assert!(!first.contains("arg0_in"), "{first}");
        assert!(!first.contains("do {"), "{first}");
        assert!(first.contains("__vol_arg3 = arg3;"), "{first}");
        assert!(first.contains("setObjectPosition(arg3,"), "{first}");
    }

    #[test]
    fn skips_already_volatile_or_written_parameter() {
        let already = "\
s32 f(u8 * volatile arg0) {
    g(arg0, arg0);
    h(arg0);
    return 0;
}
";
        assert!(run(already, "f").is_empty());

        let written = "\
s32 f(u8 *arg0) {
    arg0 += 4;
    g(arg0, arg0);
    h(arg0);
    return 0;
}
";
        assert!(run(written, "f").is_empty());
    }
}
