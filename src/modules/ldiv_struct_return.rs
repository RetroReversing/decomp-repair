//! Rewrite m2c's hidden-pointer O32 lowering of `ldiv` / `div` (`ldiv(&sp20, numer, denom, ...)`)
//! back to the standard C struct-by-value return (`ldiv_t d = ldiv(numer, denom); ... d.quot ... d.rem`).
//!
//! Under MIPS O32 (IDO / GCC), functions returning an 8-byte struct (`ldiv_t` / `div_t`:
//! `struct { s32 quot; s32 rem; }`) receive a hidden pointer to a stack return slot in `$a0`,
//! shifting `numer` into `$a1` and `denom` into `$a2`. m2c does not know `ldiv`/`div` return a
//! struct by value, so it emits a 3- or 4-argument call passing `&spXX` (or
//! `&m2c_initial_frame.view_spXX.value`) as argument 0, reads `spXX` (`quot`) and `sp(XX+4)`
//! (`rem`) afterward, and often includes a stray `$a3` fourth argument. Because the caller then
//! declares separate scalar locals or a frame union instead of an `ldiv_t`, IDO allocates an
//! extra 8 bytes of stack frame (`0x30` vs `0x28`) and shifts `$ra` and register allocation.
//!
//! Rewriting the prototype and calls back to `ldiv_t` / `div_t` struct return eliminates the
//! stray argument, restores the exact `0x28` frame and `$ra` slot, and matched an 85-instruction
//! IDO 7.1 `-O2` L'Ecuyer RNG (`func_8023499C`) directly from its m2c draft (381 -> 0).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

const FAMILY: &str = "ldiv_struct_return";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 42,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn line_start(buf: &[char], idx: usize) -> usize {
    let mut i = idx;
    while i > 0 && buf[i - 1] != '\n' {
        i -= 1;
    }
    i
}

fn line_end_with_nl(buf: &[char], idx: usize) -> usize {
    let mut i = idx;
    while i < buf.len() && buf[i] != '\n' {
        i += 1;
    }
    if i < buf.len() && buf[i] == '\n' {
        i + 1
    } else {
        i
    }
}

fn func_def_line_start(clean: &[char], name: &[char], opening: usize) -> Option<usize> {
    let name_str = to_string(name);
    let prefix = to_string(&clean[..opening]);
    let pos = prefix.rfind(&name_str)?;
    Some(line_start(clean, pos))
}

fn find_matching_paren(buf: &[char], lparen: usize, limit: usize) -> Option<usize> {
    let mut depth = 0i32;
    for i in lparen..limit {
        match buf[i] {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn split_top_level(buf: &[char], lparen: usize, rparen: usize) -> Vec<(usize, usize)> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = lparen + 1;
    for i in (lparen + 1)..rparen {
        match buf[i] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < rparen || !parts.is_empty() {
        parts.push((start, rparen));
    }
    parts
}

fn non_overlapping(edits: &[Edit]) -> bool {
    let mut sorted: Vec<(usize, usize)> = edits.iter().map(|e| (e.0, e.1)).collect();
    sorted.sort_by_key(|&(s, e)| (s, e));
    for w in sorted.windows(2) {
        if w[0].1 > w[1].0 {
            return false;
        }
    }
    true
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SlotKind {
    /// Plain m2c stack locals: `&sp20`, with `sp20` (quot) and `sp24` (rem).
    PlainSp { quot_ident: String, rem_ident: String },
    /// Frame union views: `&m2c_initial_frame.view_sp20.value` and `m2c_initial_frame.view_sp24.value`.
    FrameView {
        union_var: String,
        quot_member: String,
        rem_member: String,
    },
}

fn parse_slot_arg(arg0: &str) -> Option<SlotKind> {
    let t = arg0.trim();
    let rest = t.strip_prefix('&')?.trim();
    // Shape A: `&sp20`
    let sp_re = re(r"^sp([0-9A-Fa-f]+)$");
    let rc = cs(rest);
    if let Some(m) = sp_re.search(&rc, 0) {
        let hex = to_string(group(&rc, &m, 1));
        let off = u64::from_str_radix(&hex, 16).ok()?;
        let upper = hex.chars().any(|c| c.is_ascii_uppercase()) || !hex.chars().any(|c| c.is_ascii_lowercase());
        let rem_ident = if upper {
            format!("sp{:X}", off + 4)
        } else {
            format!("sp{:x}", off + 4)
        };
        return Some(SlotKind::PlainSp {
            quot_ident: rest.to_string(),
            rem_ident,
        });
    }
    // Shape B: `&m2c_initial_frame.view_sp20.value`
    let fv_re = re(r"^([A-Za-z_][A-Za-z0-9_]*)\.view_sp([0-9A-Fa-f]+)\.value$");
    if let Some(m) = fv_re.search(&rc, 0) {
        let union_var = to_string(group(&rc, &m, 1));
        let hex = to_string(group(&rc, &m, 2));
        let off = u64::from_str_radix(&hex, 16).ok()?;
        let upper = hex.chars().any(|c| c.is_ascii_uppercase()) || !hex.chars().any(|c| c.is_ascii_lowercase());
        let rem_member = if upper {
            format!("view_sp{:X}", off + 4)
        } else {
            format!("view_sp{:x}", off + 4)
        };
        return Some(SlotKind::FrameView {
            union_var,
            quot_member: format!("view_sp{hex}"),
            rem_member,
        });
    }
    None
}

/// Find a matching `spXX` identifier in the body (tolerating hex case differences).
fn resolve_sp_ident(body_str: &str, preferred: &str) -> String {
    if body_str.contains(preferred) {
        return preferred.to_string();
    }
    let alt = if let Some(hex) = preferred.strip_prefix("sp") {
        let lower = format!("sp{}", hex.to_ascii_lowercase());
        if body_str.contains(&lower) {
            return lower;
        }
        format!("sp{}", hex.to_ascii_uppercase())
    } else {
        preferred.to_string()
    };
    if body_str.contains(&alt) {
        alt
    } else {
        preferred.to_string()
    }
}

struct CallSite {
    stmt_start: usize,
    call_end: usize, // right after ')'
    numer: String,
    denom: String,
    slot: SlotKind,
}

fn find_div_calls(source: &[char], clean: &[char], opening: usize, end: usize, callee: &str) -> Vec<CallSite> {
    let pat = re(&format!(r"\b{callee}\s*\("));
    let mut sites = Vec::new();
    for m in finditer(&pat, clean, opening, end) {
        let (ms, me) = span(&m, 0);
        // Ensure this is a standalone statement call (preceded on its line only by whitespace).
        let ls = line_start(clean, ms);
        if clean[ls..ms].iter().any(|c| !c.is_whitespace()) {
            continue;
        }
        let lparen = me - 1;
        let Some(rparen) = find_matching_paren(clean, lparen, end) else {
            continue;
        };
        // Expect `;` after `)`.
        let mut after = rparen + 1;
        while after < end && clean[after].is_whitespace() {
            after += 1;
        }
        if after >= end || clean[after] != ';' {
            continue;
        }
        let args = split_top_level(clean, lparen, rparen);
        if args.len() < 3 || args.len() > 4 {
            continue;
        }
        let arg0 = to_string(&source[args[0].0..args[0].1]);
        let Some(slot) = parse_slot_arg(&arg0) else {
            continue;
        };
        let numer = to_string(&source[args[1].0..args[1].1]).trim().to_string();
        let denom = to_string(&source[args[2].0..args[2].1]).trim().to_string();
        if numer.is_empty() || denom.is_empty() {
            continue;
        }
        sites.push(CallSite {
            stmt_start: ms,
            call_end: rparen + 1,
            numer,
            denom,
            slot,
        });
    }
    sites
}

fn find_callee_proto(clean: &[char], def_start: usize, callee: &str) -> Option<(usize, usize)> {
    let pat = re_m(&format!(r"^[^\n]*\b{callee}\s*\([^;]*\)\s*;[^\n]*\n?"));
    let mut found = None;
    for m in finditer(&pat, clean, 0, def_start) {
        let (s, e) = span(&m, 0);
        found = Some((s, e));
    }
    found
}

fn build_variant(
    source: &[char],
    clean: &[char],
    opening: usize,
    end: usize,
    def_start: usize,
    callee: &str,
    sites: &[CallSite],
) -> Option<Text> {
    let first_slot = &sites[0].slot;
    // Require all calls to this callee to use the same return slot.
    if !sites.iter().all(|s| &s.slot == first_slot) {
        return None;
    }

    let struct_ty = if callee == "ldiv" { "ldiv_t" } else { "div_t" };
    let res_var = if callee == "ldiv" { "__ldiv_res" } else { "__div_res" };
    let body_str = to_string(&clean[opening..end]);
    let src_str = to_string(clean);

    let mut edits: Vec<Edit> = Vec::new();

    // 1. Prototype + typedef (if struct_ty is not already declared).
    let needs_typedef = !src_str.contains(&format!("}} {struct_ty};")) && !src_str.contains(&format!("struct {struct_ty}"));
    let proto_decl = if needs_typedef {
        format!(
            "typedef struct {{\n    s32 quot;\n    s32 rem;\n}} {struct_ty};\n{struct_ty} {callee}(s32, s32);\n"
        )
    } else {
        format!("{struct_ty} {callee}(s32, s32);\n")
    };
    if let Some((ps, pe)) = find_callee_proto(clean, def_start, callee) {
        edits.push((ps, pe, cs(&proto_decl)));
    } else {
        edits.push((def_start, def_start, cs(&proto_decl)));
    }

    // 2. Declare local `ldiv_t __ldiv_res;` right after `{`.
    let insert_pos = opening + 1;
    let decl_insert = if insert_pos < source.len() && source[insert_pos] == '\n' {
        format!("\n    {struct_ty} {res_var};")
    } else {
        format!("\n    {struct_ty} {res_var};\n")
    };
    edits.push((insert_pos, insert_pos, cs(&decl_insert)));

    // 3. Rewrite each call site.
    let mut call_ranges: Vec<(usize, usize)> = Vec::new();
    for site in sites {
        let repl = format!("{res_var} = {callee}({}, {})", site.numer, site.denom);
        edits.push((site.stmt_start, site.call_end, cs(&repl)));
        call_ranges.push((site.stmt_start, site.call_end));
    }

    let in_call = |pos: usize| call_ranges.iter().any(|&(s, e)| pos >= s && pos < e);

    // 4. Rewrite reads of quot/rem slots and remove obsolete slot declarations.
    match first_slot {
        SlotKind::PlainSp { quot_ident, rem_ident } => {
            let rem_actual = resolve_sp_ident(&body_str, rem_ident);
            let mut replaced_any = false;

            // Remove standalone local declarations `s32 sp20;` / `s32 sp24;`.
            for ident in [quot_ident.as_str(), rem_actual.as_str()] {
                let decl_pat = re_m(&format!(
                    r"^[ \t]*(?:s32|u32|int|long|unsigned[ \t]+int|M2C_UNK32|M2C_UNK)[ \t]+{ident}[ \t]*;[ \t]*\n?"
                ));
                let mut decl_ranges: Vec<(usize, usize)> = Vec::new();
                for m in finditer(&decl_pat, clean, opening, end) {
                    let (ds, de) = span(&m, 0);
                    edits.push((ds, de, vec![]));
                    decl_ranges.push((ds, de));
                }
                let in_decl = |pos: usize| decl_ranges.iter().any(|&(s, e)| pos >= s && pos < e);

                // Replace remaining identifier occurrences in the body.
                let id_pat = re(&format!(r"\b{ident}\b"));
                let field = if ident == quot_ident { "quot" } else { "rem" };
                for m in finditer(&id_pat, clean, opening, end) {
                    let (is, ie) = span(&m, 0);
                    if in_call(is) || in_decl(is) {
                        continue;
                    }
                    // Skip if addressed with `&` outside our rewritten calls (unsafe to rewrite).
                    let mut p = is;
                    while p > opening && clean[p - 1].is_whitespace() {
                        p -= 1;
                    }
                    if p > opening && clean[p - 1] == '&' {
                        return None;
                    }
                    edits.push((is, ie, cs(&format!("{res_var}.{field}"))));
                    replaced_any = true;
                }
            }
            if !replaced_any {
                return None;
            }
        }
        SlotKind::FrameView {
            union_var,
            quot_member,
            rem_member,
        } => {
            let mut replaced_any = false;
            for (member, field) in [(quot_member.as_str(), "quot"), (rem_member.as_str(), "rem")] {
                let pat = re(&format!(r"\b{union_var}\s*\.\s*{member}\s*\.\s*value\b"));
                for m in finditer(&pat, clean, opening, end) {
                    let (ms, me) = span(&m, 0);
                    if in_call(ms) {
                        continue;
                    }
                    edits.push((ms, me, cs(&format!("{res_var}.{field}"))));
                    replaced_any = true;
                }
            }
            if !replaced_any {
                return None;
            }
            // If `union_var` is no longer referenced outside the union declaration itself, drop the union.
            let union_decl_pat = re(&format!(r"union\s*\{{[\s\S]*?\}}\s*{union_var}\s*;"));
            if let Some(um) = union_decl_pat.search(clean, opening) {
                let (us, ue) = span(&um, 0);
                if ue <= end {
                    let line_s = line_start(clean, us);
                    let line_e = line_end_with_nl(clean, ue);
                    let var_pat = re(&format!(r"\b{union_var}\b"));
                    let mut still_used = false;
                    for vm in finditer(&var_pat, clean, opening, end) {
                        let (vs, _) = span(&vm, 0);
                        if vs >= line_s && vs < line_e {
                            continue;
                        }
                        if in_call(vs) {
                            continue;
                        }
                        // Check if this occurrence is already covered by a member replacement edit.
                        let covered = edits.iter().any(|&(es, ee, _)| vs >= es && vs < ee);
                        if !covered {
                            still_used = true;
                            break;
                        }
                    }
                    if !still_used {
                        edits.push((line_s, line_e, vec![]));
                    }
                }
            }
        }
    }

    if !non_overlapping(&edits) {
        return None;
    }
    edits.sort_by_key(|e| (e.0, e.1));
    let cand = edit(source, &edits);
    if cand != source {
        Some(cand)
    } else {
        None
    }
}

fn fold_global_fixup_temps(source: &[char], name: &[char]) -> Option<Text> {
    let mut cur = source.to_vec();
    let mut changed = false;

    // Pattern B:
    //   temp = EXPR;
    //   G = temp;
    //   var = temp;
    //   if (temp <op> 0) {
    //       var = temp <aop> K;
    //       G = var;
    //   }
    let pat_b = re_m(concat!(
        r"^([ \t]*)([A-Za-z_][A-Za-z0-9_]*)\s*=\s*([^;\n]+);\n",
        r"[ \t]*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*\2\s*;\n",
        r"[ \t]*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*\2\s*;\n",
        r"[ \t]*if\s*\(\s*\2\s*(<=|>=|<|>|==|!=)\s*([^)\n]+)\)\s*\{\n",
        r"([ \t]*)\5\s*=\s*\2\s*(\+|-)\s*([^;\n]+);\n",
        r"[ \t]*\4\s*=\s*\5\s*;\n",
        r"[ \t]*\}",
    ));

    // Pattern A:
    //   temp = EXPR;
    //   G = temp;
    //   if (temp <op> 0) {
    //       G = temp <aop> K;
    //   }
    let pat_a = re_m(concat!(
        r"^([ \t]*)([A-Za-z_][A-Za-z0-9_]*)\s*=\s*([^;\n]+);\n",
        r"[ \t]*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*\2\s*;\n",
        r"[ \t]*if\s*\(\s*\2\s*(<=|>=|<|>|==|!=)\s*([^)\n]+)\)\s*\{\n",
        r"([ \t]*)\4\s*=\s*\2\s*(\+|-)\s*([^;\n]+);\n",
        r"[ \t]*\}",
    ));

    for _ in 0..8 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let mut step_done = false;

        if let Some(m) = finditer(&pat_b, clean, part.opening, part.end).into_iter().next() {
            let (ms, me) = span(&m, 0);
            let indent = to_string(group(&cur, &m, 1));
            let temp = to_string(group(&cur, &m, 2));
            let expr = to_string(group(&cur, &m, 3));
            let global = to_string(group(&cur, &m, 4));
            let var = to_string(group(&cur, &m, 5));
            let op = to_string(group(&cur, &m, 6));
            let rhs = to_string(group(&cur, &m, 7));
            let indent2 = to_string(group(&cur, &m, 8));
            let aop = to_string(group(&cur, &m, 9));
            let k = to_string(group(&cur, &m, 10));

            let temp_decl_pat = re_m(&format!(
                r"^[ \t]*(?:s32|u32|int|long|unsigned[ \t]+int)[ \t]+{temp}[ \t]*;[ \t]*\n?"
            ));
            let var_decl_pat = re_m(&format!(
                r"^[ \t]*(?:s32|u32|int|long|unsigned[ \t]+int)[ \t]+{var}[ \t]*;[ \t]*\n?"
            ));
            let temp_decl = finditer(&temp_decl_pat, clean, part.opening, part.end).into_iter().next().map(|dm| span(&dm, 0));
            let var_decl = finditer(&var_decl_pat, clean, part.opening, part.end).into_iter().next().map(|dm| span(&dm, 0));

            // Ensure `temp` is not used outside [ms, me) and its declaration.
            let temp_id = re(&format!(r"\b{temp}\b"));
            let temp_used_outside = finditer(&temp_id, clean, part.opening, part.end).iter().any(|im| {
                let (is, _) = span(im, 0);
                let in_block = is >= ms && is < me;
                let in_decl = temp_decl.is_some_and(|(ds, de)| is >= ds && is < de);
                !in_block && !in_decl
            });

            // Ensure `var` is not assigned again outside [ms, me).
            let var_assign = re(&format!(r"\b{var}\s*(?:=|\+=|-=|\*=|/=|&=|\|=|\^=)"));
            let var_reassigned = finditer(&var_assign, clean, part.opening, part.end).iter().any(|im| {
                let (is, _) = span(im, 0);
                !(is >= ms && is < me)
            });

            if !temp_used_outside && !var_reassigned && temp != global && var != global {
                let mut edits: Vec<Edit> = Vec::new();
                let repl = format!(
                    "{indent}{global} = {expr};\n{indent}if ({global} {op} {rhs}) {{\n{indent2}{global} {aop}= {k};\n{indent}}}"
                );
                edits.push((ms, me, cs(&repl)));
                if let Some((ds, de)) = temp_decl {
                    edits.push((ds, de, vec![]));
                }
                if let Some((ds, de)) = var_decl {
                    edits.push((ds, de, vec![]));
                }
                let var_id = re(&format!(r"\b{var}\b"));
                for im in finditer(&var_id, clean, part.opening, part.end) {
                    let (is, ie) = span(&im, 0);
                    let in_block = is >= ms && is < me;
                    let in_decl = var_decl.is_some_and(|(ds, de)| is >= ds && is < de);
                    if !in_block && !in_decl {
                        edits.push((is, ie, cs(&global)));
                    }
                }
                if non_overlapping(&edits) {
                    edits.sort_by_key(|e| (e.0, e.1));
                    cur = edit(&cur, &edits);
                    changed = true;
                    step_done = true;
                }
            }
        }

        if step_done {
            continue;
        }

        if let Some(m) = finditer(&pat_a, clean, part.opening, part.end).into_iter().next() {
            let (ms, me) = span(&m, 0);
            let indent = to_string(group(&cur, &m, 1));
            let temp = to_string(group(&cur, &m, 2));
            let expr = to_string(group(&cur, &m, 3));
            let global = to_string(group(&cur, &m, 4));
            let op = to_string(group(&cur, &m, 5));
            let rhs = to_string(group(&cur, &m, 6));
            let indent2 = to_string(group(&cur, &m, 7));
            let aop = to_string(group(&cur, &m, 8));
            let k = to_string(group(&cur, &m, 9));

            let temp_decl_pat = re_m(&format!(
                r"^[ \t]*(?:s32|u32|int|long|unsigned[ \t]+int)[ \t]+{temp}[ \t]*;[ \t]*\n?"
            ));
            let temp_decl = finditer(&temp_decl_pat, clean, part.opening, part.end).into_iter().next().map(|dm| span(&dm, 0));

            let temp_id = re(&format!(r"\b{temp}\b"));
            let temp_used_outside = finditer(&temp_id, clean, part.opening, part.end).iter().any(|im| {
                let (is, _) = span(im, 0);
                let in_block = is >= ms && is < me;
                let in_decl = temp_decl.is_some_and(|(ds, de)| is >= ds && is < de);
                !in_block && !in_decl
            });

            if !temp_used_outside && temp != global {
                let mut edits: Vec<Edit> = Vec::new();
                let repl = format!(
                    "{indent}{global} = {expr};\n{indent}if ({global} {op} {rhs}) {{\n{indent2}{global} {aop}= {k};\n{indent}}}"
                );
                edits.push((ms, me, cs(&repl)));
                if let Some((ds, de)) = temp_decl {
                    edits.push((ds, de, vec![]));
                }
                if non_overlapping(&edits) {
                    edits.sort_by_key(|e| (e.0, e.1));
                    cur = edit(&cur, &edits);
                    changed = true;
                    step_done = true;
                }
            }
        }

        if !step_done {
            break;
        }
    }

    if changed && cur != source {
        Some(cur)
    } else {
        None
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(def_start) = func_def_line_start(clean, name, part.opening) else {
        return vec![];
    };

    let mut out: Vec<(Text, Text)> = Vec::new();
    let mut seen: HashSet<Text> = HashSet::new();

    for callee in ["ldiv", "div"] {
        let sites = find_div_calls(source, clean, part.opening, part.end, callee);
        if sites.is_empty() {
            continue;
        }
        if let Some(cand) = build_variant(source, clean, part.opening, part.end, def_start, callee, &sites) {
            if seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand.clone()));
            }
            if let Some(folded) = fold_global_fixup_temps(&cand, name) {
                if seen.insert(folded.clone()) {
                    out.push((cs(FAMILY), folded));
                }
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ldiv_struct_return.variants" => {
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
    fn rewrites_m2c_ldiv_plain_sp_locals() {
        let src = cs(
            "M2C_UNK ldiv(s32 *, s32, M2C_UNK, s32 *);           /* extern */\n\
extern f32 gRandNormDivisor;\n\
extern s32 gRandState1;\n\
extern s32 gRandState2;\n\
\n\
f32 func_8023499C(void) {\n\
    s32 sp24;\n\
    s32 sp20;\n\
    s32 temp_t0;\n\
    s32 temp_t6;\n\
    s32 var_v0;\n\
    s32 var_v1;\n\
\n\
    ldiv(&sp20, gRandState1, 0xD1A4, &gRandState1);\n\
    temp_t0 = (sp24 * 0x9C4E) - (sp20 * 0x2FB3);\n\
    gRandState1 = temp_t0;\n\
    if (temp_t0 < 0) {\n\
        gRandState1 = temp_t0 + 0x7FFFFFAB;\n\
    }\n\
    ldiv(&sp20, gRandState2, 0xCE26, &gRandState1);\n\
    temp_t6 = (sp24 * 0x9EF4) - (sp20 * 0xECF);\n\
    gRandState2 = temp_t6;\n\
    var_v0 = temp_t6;\n\
    if (temp_t6 < 0) {\n\
        var_v0 = temp_t6 + 0x7FFFFF07;\n\
        gRandState2 = var_v0;\n\
    }\n\
    var_v1 = gRandState1 - var_v0;\n\
    if (var_v1 <= 0) {\n\
        var_v1 += 0x7FFFFFAA;\n\
    }\n\
    return (f32) (var_v1 - 1) / gRandNormDivisor;\n\
}\n",
        );
        let res = variants(&src, &cs("func_8023499C"));
        assert_eq!(res.len(), 2);
        let out = to_string(&res[0].1);
        assert!(out.contains("} ldiv_t;"));
        assert!(out.contains("ldiv_t ldiv(s32, s32);"));
        assert!(out.contains("ldiv_t __ldiv_res;"));
        assert!(out.contains("__ldiv_res = ldiv(gRandState1, 0xD1A4);"));
        assert!(out.contains("__ldiv_res = ldiv(gRandState2, 0xCE26);"));
        assert!(out.contains("(__ldiv_res.rem * 0x9C4E) - (__ldiv_res.quot * 0x2FB3)"));
        assert!(out.contains("(__ldiv_res.rem * 0x9EF4) - (__ldiv_res.quot * 0xECF)"));
        assert!(!out.contains("s32 sp20;"));
        assert!(!out.contains("s32 sp24;"));

        let folded = to_string(&res[1].1);
        assert!(folded.contains("gRandState1 = (__ldiv_res.rem * 0x9C4E) - (__ldiv_res.quot * 0x2FB3);"));
        assert!(folded.contains("if (gRandState1 < 0) {"));
        assert!(folded.contains("gRandState1 += 0x7FFFFFAB;"));
        assert!(folded.contains("gRandState2 = (__ldiv_res.rem * 0x9EF4) - (__ldiv_res.quot * 0xECF);"));
        assert!(folded.contains("if (gRandState2 < 0) {"));
        assert!(folded.contains("gRandState2 += 0x7FFFFF07;"));
        assert!(folded.contains("var_v1 = gRandState1 - gRandState2;"));
        assert!(!folded.contains("s32 temp_t0;"));
        assert!(!folded.contains("s32 temp_t6;"));
        assert!(!folded.contains("s32 var_v0;"));
    }

    #[test]
    fn rewrites_m2c_frame_union_ldiv() {
        let src = cs(
            "s32 ldiv(s32 *, s32, s32, s32 *);\n\
extern s32 gState;\n\
s32 caller(void) {\n\
    union {\n\
        unsigned char bytes[40];\n\
        struct { unsigned char pad[32]; s32 value; } view_sp20;\n\
        struct { unsigned char pad[36]; s32 value; } view_sp24;\n\
    } m2c_initial_frame;\n\
    ldiv(&m2c_initial_frame.view_sp20.value, gState, 0xD1A4, &gState);\n\
    return (m2c_initial_frame.view_sp24.value * 4) - m2c_initial_frame.view_sp20.value;\n\
}\n",
        );
        let res = variants(&src, &cs("caller"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("ldiv_t ldiv(s32, s32);"));
        assert!(out.contains("ldiv_t __ldiv_res;"));
        assert!(out.contains("__ldiv_res = ldiv(gState, 0xD1A4);"));
        assert!(out.contains("(__ldiv_res.rem * 4) - __ldiv_res.quot"));
        assert!(!out.contains("m2c_initial_frame"));
    }

    #[test]
    fn rewrites_div_to_div_t() {
        let src = cs(
            "void div(s32 *, s32, s32);\n\
s32 caller(s32 a, s32 b) {\n\
    s32 sp18;\n\
    s32 sp1C;\n\
    div(&sp18, a, b);\n\
    return sp18 + sp1C;\n\
}\n",
        );
        let res = variants(&src, &cs("caller"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("} div_t;"));
        assert!(out.contains("div_t div(s32, s32);"));
        assert!(out.contains("div_t __div_res;"));
        assert!(out.contains("__div_res = div(a, b);"));
        assert!(out.contains("return __div_res.quot + __div_res.rem;"));
    }

    #[test]
    fn skips_already_struct_returning_ldiv() {
        let src = cs(
            "typedef struct { s32 quot; s32 rem; } ldiv_t;\n\
ldiv_t ldiv(s32, s32);\n\
s32 caller(s32 a) {\n\
    ldiv_t d;\n\
    d = ldiv(a, 10);\n\
    return d.quot + d.rem;\n\
}\n",
        );
        assert!(variants(&src, &cs("caller")).is_empty());
    }
}
