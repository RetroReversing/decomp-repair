//! Rust-only repair: pass an unused signature parameter on to a callee, optionally collapsing
//! chained `argN_in` / `argN_in_in` parameter-copy-clobber scaffolding in the same step.
//!
//! Unlike `passthrough_param_gap` (which handles a parameter missing from the signature), a saved
//! best often already declares an unused parameter (`void f(void *arg0_in_in, s32 arg1, s32 arg2)`)
//! alongside an `arg0_in_in -> arg0_in -> arg0` zero-clobber copy chain. Under IDO 7.1 `-O2`,
//! leaving `arg1` unused emits an extra entry home store (`sw $a1, 0x1c($sp)`), while the
//! parameter-copy chain inflates the stack frame (`0x20` vs `0x18`) and hides `$a0`'s home store.
//! Neither edit improves the score alone; passing `arg1` into the callee whose `$a1` slot is live
//! from entry (`func_80287E54(arg0->field_F0, arg1)`) while collapsing the `_in` chain closes
//! `aero-fighters-assaul` `func_8029583C` from score 13 to 0 in one step.
use std::collections::HashSet;

use super::aero_text::{match_close, split_top, text, trim_span};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unused_param_passthrough",
    families: &["unused_param_passthrough"],
    needs: &["source", "name", "asm"],
    order: 93,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "unused_param_passthrough";
const MAX_CHILDREN: usize = 12;

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let fname = text(name, 0, name.len());
    let head = text(clean, 0, part.opening);
    let Some(at) = head.rfind(&format!("{fname}(")) else { return vec![] };
    let list_from = at + fname.len() + 1;
    let Some(list_to) = head.rfind(')') else { return vec![] };
    if list_to < list_from {
        return vec![];
    }
    let params = split_top(clean, list_from, list_to, ",");
    if params.is_empty() {
        return vec![];
    }

    // Collect unused parameters in register-argument positions (0..4).
    let mut unused: Vec<(usize, String)> = vec![];
    for (idx, &(a, b)) in params.iter().enumerate() {
        if idx >= 4 {
            break;
        }
        let p = text(clean, a, b);
        let Some(pname) = param_ident(&p) else { continue };
        if !pname.starts_with("arg") || pname.ends_with("_in") {
            continue;
        }
        let use_re = re(&format!(r"\b{pname}\b"));
        if finditer(&use_re, clean, part.opening, part.end).is_empty() {
            unused.push((idx, pname));
        }
    }
    if unused.is_empty() {
        return vec![];
    }

    let copy_fold = in_param_chain_edits(clean, &params, part.opening, part.end);
    let mut out = vec![];
    let mut seen: HashSet<Vec<char>> = HashSet::new();

    for &(k, ref arg) in &unused {
        for m in finditer(&re(r"\b([A-Za-z_]\w*)\s*\("), clean, part.opening, part.end) {
            let callee = text(clean, m[2].unwrap(), m[3].unwrap());
            if callee == fname
                || callee.starts_with("M2C_")
                || matches!(callee.as_str(), "if" | "while" | "switch" | "for" | "return" | "sizeof")
            {
                continue;
            }
            let open = m[1].unwrap() - 1;
            let Some(close) = match_close(clean, open) else { continue };
            let args = split_top(clean, open + 1, close, ",");
            let is_zero_arg = args.is_empty()
                || (args.len() == 1
                    && trim_span(clean, args[0].0, args[0].1).0 == trim_span(clean, args[0].0, args[0].1).1);
            let arg_count = if is_zero_arg { 0 } else { args.len() };
            if arg_count < k || !still_there(asm, &callee, k, arg_count) {
                continue;
            }

            // Inspect prototype before the function (if present).
            let proto_re = re(&format!(r"\b{callee}\s*\(([^()]*)\)\s*;"));
            let Some(pm) = finditer(&proto_re, clean, 0, at).first().cloned() else { continue };
            let p_start = pm[2].unwrap();
            let p_end = pm[3].unwrap();
            let proto_inner = text(clean, p_start, p_end);
            let proto_trim = proto_inner.trim();
            let is_knr_empty = proto_trim.is_empty();
            let is_void_proto = proto_trim == "void";

            let mut site_edits = vec![];
            if is_knr_empty {
                // K&R unprototyped declaration `T callee();` already accepts any argument count.
                if arg_count == 0 && k == 0 {
                    site_edits.push((open + 1, close, cs(arg)));
                } else if k < arg_count {
                    let arg_at = trim_span(clean, args[k].0, args[k].1).0;
                    site_edits.push((arg_at, arg_at, cs(&format!("{arg}, "))));
                } else if k == arg_count && k > 0 {
                    let arg_end = trim_span(clean, args[k - 1].0, args[k - 1].1).1;
                    site_edits.push((arg_end, arg_end, cs(&format!(", {arg}"))));
                } else {
                    continue;
                }
            } else {
                let tys = split_top(clean, p_start, p_end, ",");
                let proto_count = if is_void_proto { 0 } else { tys.len() };
                if proto_count != arg_count {
                    continue;
                }
                if arg_count == 0 && k == 0 {
                    site_edits.push((open + 1, close, cs(arg)));
                    site_edits.push((p_start, p_end, cs("s32")));
                } else if k < arg_count {
                    let arg_at = trim_span(clean, args[k].0, args[k].1).0;
                    let ty_at = trim_span(clean, tys[k].0, tys[k].1).0;
                    site_edits.push((arg_at, arg_at, cs(&format!("{arg}, "))));
                    site_edits.push((ty_at, ty_at, cs("s32, ")));
                } else if k == arg_count && k > 0 {
                    let arg_end = trim_span(clean, args[k - 1].0, args[k - 1].1).1;
                    let ty_end = trim_span(clean, tys[k - 1].0, tys[k - 1].1).1;
                    site_edits.push((arg_end, arg_end, cs(&format!(", {arg}"))));
                    site_edits.push((ty_end, ty_end, cs(", s32")));
                } else {
                    continue;
                }
            }

            if !copy_fold.is_empty() {
                let mut combined = site_edits.clone();
                combined.extend(copy_fold.iter().cloned());
                let cand = edit(source, &combined);
                if cand != source && seen.insert(cand.clone()) {
                    out.push((cs(FAMILY), cand));
                    if out.len() >= MAX_CHILDREN {
                        return out;
                    }
                }
            }
            let cand = edit(source, &site_edits);
            if cand != source && seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand));
                if out.len() >= MAX_CHILDREN {
                    return out;
                }
            }
        }
    }

    out
}

/// Whether the listing's first call is to `callee` with the caller's own `$ak` still in place, and, where arguments move
/// up to make room, the register the last one moves into is filled.
fn still_there(asm: &[char], callee: &str, k: usize, count: usize) -> bool {
    let listing: String = asm.iter().collect();
    let first = listing.lines().filter_map(super::call_arity_from_registers::instruction).find(|i| i.starts_with("jal"));
    if first.and_then(|i| i.split_whitespace().nth(1).map(str::to_string)).as_deref() != Some(callee) {
        return false;
    }
    let written = super::call_arity_from_registers::written_before(asm, callee);
    // each argument that moves up has its register filled, or past `$a3` its stack slot
    let stacked = count < 4 || listing.contains(&format!(", 0x{:X}($sp)", 4 * count));
    written.first().is_some_and(|w| w[k].is_none() && (k == count || stacked && (k + 1..=count.min(3)).all(|r| w[r].is_some())))
}

fn param_ident(param: &str) -> Option<String> {
    let trimmed = param.trim();
    if trimmed.is_empty() || trimmed == "void" || trimmed == "..." {
        return None;
    }
    let ident = trimmed
        .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next()?;
    if ident.is_empty() || ident.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    Some(ident.to_string())
}

/// Collapse single (`argN_in -> argN`) or chained (`argN_in_in -> argN_in -> argN`) parameter
/// copy-and-zero-clobber scaffolding back into the parameter itself.
fn in_param_chain_edits(
    clean: &[char],
    params: &[(usize, usize)],
    open_brace: usize,
    end_brace: usize,
) -> Vec<(usize, usize, Vec<char>)> {
    let mut edits = vec![];
    for &(pa, pb) in params {
        let p = text(clean, pa, pb);
        let Some(pname) = param_ident(&p) else { continue };
        if !pname.starts_with("arg") || !pname.ends_with("_in") {
            continue;
        }
        // Build the chain: e.g. ["arg0_in_in", "arg0_in", "arg0"].
        let mut chain = vec![pname.clone()];
        let mut cur = pname.as_str();
        while let Some(next) = cur.strip_suffix("_in") {
            chain.push(next.to_string());
            cur = next;
        }
        if chain.len() < 2 || !cur.strip_prefix("arg").is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit())) {
            continue;
        }
        let param_re = re(&format!(r"\b{}\b", chain[0]));
        let Some(pm) = finditer(&param_re, clean, pa, pb).last().cloned() else { continue };

        let mut step_edits = vec![];
        let mut ok = true;
        for w in chain.windows(2) {
            let src_name = &w[0];
            let dst_name = &w[1];
            let decl_re = re(&format!(r"(?m)^[ \t]*[A-Za-z_][\w \t\*]*\b{dst_name}[ \t]*;[ \t]*\r?\n?"));
            let copy_re = re(&format!(r"(?m)^[ \t]*{dst_name}[ \t]*=[ \t]*{src_name}[ \t]*;[ \t]*\r?\n?"));
            let zero_re = re(&format!(r"(?m)^[ \t]*{src_name}[ \t]*=[ \t]*0[uUlL]*[ \t]*;[ \t]*\r?\n?"));
            let decls = finditer(&decl_re, clean, open_brace, end_brace);
            let copies = finditer(&copy_re, clean, open_brace, end_brace);
            if decls.len() != 1 || copies.len() != 1 {
                ok = false;
                break;
            }
            let zeros = finditer(&zero_re, clean, open_brace, end_brace);
            if zeros.len() > 1 {
                ok = false;
                break;
            }
            // Verify `src_name` is only used by this chain (plus the previous step's decl/copy if intermediate).
            let src_uses = finditer(&re(&format!(r"\b{src_name}\b")), clean, open_brace, end_brace).len();
            let expected = if src_name == &chain[0] {
                1 + zeros.len()
            } else {
                // Intermediate: 1 decl + 1 lhs of previous copy + 1 rhs of this copy + optional zero.
                3 + zeros.len()
            };
            if src_uses != expected {
                ok = false;
                break;
            }
            step_edits.push((decls[0][0].unwrap(), decls[0][1].unwrap(), vec![]));
            step_edits.push((copies[0][0].unwrap(), copies[0][1].unwrap(), vec![]));
            if let Some(z) = zeros.first() {
                step_edits.push((z[0].unwrap(), z[1].unwrap(), vec![]));
            }
        }
        if ok {
            let final_name = chain.last().unwrap();
            edits.push((pm[0].unwrap(), pm[1].unwrap(), cs(final_name)));
            edits.extend(step_edits);
        }
    }
    edits
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unused_param_passthrough.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]), &text_of(a.get(2).copied().unwrap_or("")));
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

    #[test]
    fn collapses_chained_in_scaffold_and_passes_unused_arg1() {
        let src = "\
s32 func_80287C54();
s32 func_80287E54();

typedef struct { unsigned char field_0; unsigned char pad_1[127]; short field_80; unsigned char pad_82[110]; int field_F0; } __repair_record_arg0;
void func_8029583C(void *arg0_in_in, s32 arg1, s32 arg2) {
  void * arg0_in;
  void * arg0;
  arg0_in = arg0_in_in;
  arg0_in_in = 0;
  arg0 = arg0_in;
  arg0_in = 0;
    if (((__repair_record_arg0*)arg0)->field_80 == 1) {
        func_80287E54(((__repair_record_arg0*)arg0)->field_F0);
        if (((__repair_record_arg0*)arg0)->field_0 != 0) {
            func_80287C54(((__repair_record_arg0*)arg0)->field_F0, 1, arg0);
        }
    }
}
";
        let res = variants(&cs(src), &cs("func_8029583C"), &cs("jal func_80287E54\nnop\n"));
        assert!(!res.is_empty());
        let first: String = res[0].1.iter().collect();
        assert!(
            first.contains("void func_8029583C(void *arg0, s32 arg1, s32 arg2)")
                && first.contains("func_80287E54(((__repair_record_arg0*)arg0)->field_F0, arg1);")
                && !first.contains("arg0_in")
                && !first.contains("void * arg0;"),
            "{first}"
        );
    }

    #[test]
    fn widens_typed_prototype_for_unused_param() {
        let src = "\
void helper(s32);
void f(s32 arg0, s32 arg1, s32 arg2) {
    helper(arg0);
}
";
        let res = variants(&cs(src), &cs("f"), &cs("jal helper\nnop\n"));
        assert_eq!(res.len(), 1);
        for gone in ["", "li $a1, 3\njal helper\nnop\n", "jal g\nnop\njal helper\nnop\n"] {
            assert!(variants(&cs(src), &cs("f"), &cs(gone)).is_empty(), "{gone}");
        }
        let t: String = res[0].1.iter().collect();
        assert!(
            t.contains("void helper(s32, s32);") && t.contains("helper(arg0, arg1);"),
            "{t}"
        );
    }

    #[test]
    fn skips_when_all_params_are_used() {
        let src = "\
void helper(s32);
void f(s32 arg0, s32 arg1) {
    if (arg1) helper(arg0);
}
";
        let res = variants(&cs(src), &cs("f"), &cs("jal helper\nnop\n"));
        assert!(res.is_empty());
    }
    #[test]
    fn a_leading_parameter_moves_the_others_into_filled_registers_and_the_stack() {
        let asm = |slot: &str| cs(&format!("li $a1, 1\nli $a2, 2\nli $a3, 3\nsw $t0, {slot}($sp)\njal helper\nnop\n"));
        assert!(still_there(&asm("0x10"), "helper", 0, 4));
        assert!(!still_there(&asm("0x20"), "helper", 0, 4));
        assert!(!still_there(&cs("li $a2, 2\njal helper\nnop\n"), "helper", 0, 2));
    }

}
