//! Rust-only repair: turn a switch's constant return variable into direct `return K;`
//! statements and inline single-use condition temporaries (`t = expr; if (t != 0)`) as
//! truthy conditions (`if (expr)`, omitting `!= 0`).
//!
//! Under IDO 7.1 `-O2`, writing `if (x + 1 != 0)` causes the compiler to fold the test
//! into `x != -1`, whereas `if (x + 1)` keeps `addiu $t9, $t8, 1; beqz $t9`. Holding the
//! sum in a temporary `s32 t` and the switch result in `s32 ret` avoids the fold but
//! perturbs register allocation (`ret` lands in `$v1` instead of `$v0`). Combining direct
//! constant returns with truthy condition inlining closes `func_802C57D8` in Aero Fighters
//! Assault from 310 -> 0 in a single step, where each half alone regresses (2200 / 2675).

use std::collections::HashSet;

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_constant_return_truthy",
    families: &["switch_constant_return_truthy"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "switch_constant_return_truthy";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

fn to_string(chars: &[char]) -> String {
    chars.iter().collect()
}

fn rewrite_switch_constant_returns(
    source: &[char],
    clean: &[char],
    opening: usize,
    end: usize,
) -> Option<Vec<char>> {
    let body_start = opening;
    let body = slice(clean, body_start, end);

    let tail_re = re(&format!(r"\breturn\s+({IDENT})\s*;\s*\}}\s*$"));
    let tail_m = tail_re.search(body, 0)?;
    let var = to_string(group(body, &tail_m, 1));
    let var_esc = to_string(&escape(&cs(&var)));
    let ret_pos = body_start + span(&tail_m, 0).0;

    // Locate the switch whose closing brace immediately precedes `return <var>;`.
    let sw_re = re(r"\bswitch\s*\(");
    let sw_matches = finditer(&sw_re, clean, opening, ret_pos);
    let mut target_sw = None;
    let ws_only = re(r"^\s*$");
    for sw in &sw_matches {
        let after_kw = span(sw, 0).1 - 1;
        let Some(cond_close) = close(clean, after_kw, '(', ')') else {
            continue;
        };
        let Some(rel_brace) = clean[cond_close..ret_pos].iter().position(|&c| c == '{') else {
            continue;
        };
        let sw_open = cond_close + rel_brace;
        let Some(sw_close) = close(clean, sw_open, '{', '}') else {
            continue;
        };
        if sw_close <= ret_pos && ws_only.search(slice(clean, sw_close, ret_pos), 0).is_some() {
            target_sw = Some((sw_open, sw_close));
            break;
        }
    }
    let (sw_open, sw_close) = target_sw?;

    // Require `default:` and no nested loops or inner switches so every `break;` belongs to this switch.
    let sw_body = slice(clean, sw_open, sw_close);
    if re(r"\bdefault\s*:").search(sw_body, 0).is_none() {
        return None;
    }
    if re(r"\b(?:for|while|do|switch)\b").search(sw_body, 0).is_some() {
        return None;
    }

    // Find the scalar declaration of `<var>` before the switch.
    let decl_re = re_m(&format!(
        r"^[ \t]*(?:register\s+)?(?:unsigned\s+|signed\s+)?[A-Za-z_]\w*\s+{var_esc}\s*;[ \t]*\n"
    ));
    let decl_m = decl_re.search(slice(clean, opening, sw_open), 0)?;
    let (d0, d1) = span(&decl_m, 0);

    // Every use of `<var>` in the function must be its declaration, constant assignments inside
    // the switch, and the final `return <var>;`.
    let use_re = re(&format!(r"(?<![\w.>]){var_esc}\b"));
    let uses = finditer(&use_re, clean, opening, end);

    let assign_re = re_m(&format!(
        r"^([ \t]*){var_esc}\s*=\s*({NUMBER})\s*;[ \t]*\n"
    ));
    let assigns = finditer(&assign_re, clean, sw_open, sw_close);
    if assigns.len() < 2 || uses.len() != assigns.len() + 2 {
        return None;
    }

    let mut edits: Vec<Edit> = Vec::new();
    edits.push((opening + d0, opening + d1, vec![]));

    for m in &assigns {
        let (a0, a1) = span(m, 0);
        let indent = group(clean, m, 1);
        let val = group(clean, m, 2);
        let mut repl = indent.to_vec();
        repl.extend_from_slice(&cs("return "));
        repl.extend_from_slice(val);
        repl.extend_from_slice(&cs(";\n"));
        edits.push((a0, a1, repl));
    }

    // Remove switch-level `break;` lines inside the switch.
    let brk_re = re_m(r"^[ \t]*break\s*;[ \t]*\n");
    for m in finditer(&brk_re, clean, sw_open, sw_close) {
        let (b0, b1) = span(&m, 0);
        edits.push((b0, b1, vec![]));
    }

    // Remove the trailing `return <var>;` line.
    let ret_line_re = re_m(&format!(r"^[ \t]*return\s+{var_esc}\s*;[ \t]*\n?"));
    let ret_line_m = ret_line_re.search(slice(clean, sw_close, end), 0)?;
    let (r0, r1) = span(&ret_line_m, 0);
    edits.push((sw_close + r0, sw_close + r1, vec![]));

    let out = edit(source, &edits);
    if out != source {
        Some(out)
    } else {
        None
    }
}

fn rewrite_truthy_cond_temp(
    source: &[char],
    clean: &[char],
    opening: usize,
    end: usize,
) -> Option<Vec<char>> {
    let decl_re = re_m(&format!(
        r"^[ \t]*(?:register\s+)?(?:unsigned\s+|signed\s+)?[A-Za-z_]\w*\s+({IDENT})\s*;[ \t]*\n"
    ));
    let decls = finditer(&decl_re, clean, opening, end);
    let mut edits: Vec<Edit> = Vec::new();

    for d in &decls {
        let (d0, d1) = span(d, 0);
        let tmp = to_string(group(clean, d, 1));
        let tmp_esc = to_string(&escape(&cs(&tmp)));

        let pair_re = re_m(&format!(
            r"^[ \t]*{tmp_esc}\s*=\s*([^;\n]+?)\s*;[ \t]*\n([ \t]*)if\s*\(\s*{tmp_esc}\s*(!=|==)\s*0\s*\)"
        ));
        let pairs = finditer(&pair_re, clean, opening, end);
        if pairs.is_empty() {
            continue;
        }

        let use_re = re(&format!(r"(?<![\w.>]){tmp_esc}\b"));
        let uses = finditer(&use_re, clean, opening, end);
        if uses.len() != 1 + 2 * pairs.len() {
            continue;
        }

        edits.push((d0, d1, vec![]));
        for p in &pairs {
            let (p0, p1) = span(p, 0);
            let expr = group(source, p, 1);
            let indent = group(source, p, 2);
            let op = to_string(group(clean, p, 3));
            let mut repl = indent.to_vec();
            if op == "!=" {
                repl.extend_from_slice(&cs("if ("));
                repl.extend_from_slice(expr);
                repl.push(')');
            } else {
                repl.extend_from_slice(&cs("if (!("));
                repl.extend_from_slice(expr);
                repl.extend_from_slice(&cs("))"));
            }
            edits.push((p0, p1, repl));
        }
    }

    if edits.is_empty() {
        return None;
    }
    let out = edit(source, &edits);
    if out != source {
        Some(out)
    } else {
        None
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };

    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if let Some(ret_cand) = rewrite_switch_constant_returns(source, &part.clean, part.opening, part.end) {
        if let Some(ret_part) = view(&ret_cand, name) {
            if let Some(combined) = rewrite_truthy_cond_temp(
                &ret_cand,
                &ret_part.clean,
                ret_part.opening,
                ret_part.end,
            ) {
                if combined != source && seen.insert(combined.clone()) {
                    out.push((cs(FAMILY), combined));
                }
            }
        }
        if ret_cand != source && seen.insert(ret_cand.clone()) {
            out.push((cs(FAMILY), ret_cand));
        }
    }

    if let Some(truthy_cand) = rewrite_truthy_cond_temp(source, &part.clean, part.opening, part.end) {
        if truthy_cand != source && seen.insert(truthy_cand.clone()) {
            out.push((cs(FAMILY), truthy_cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_constant_return_truthy.variants" => {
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
    fn combines_switch_direct_returns_and_truthy_cond_inline() {
        let src = cs(r#"s32 func_802C57D8(void *arg0, s32 arg1, void *arg2) {
    s32 temp_v0;
    s32 t;
    s32 ret;

    temp_v0 = func_80318784(arg1);
    switch (temp_v0) {
    case 4:
    case 11:
        if (*(s32 *)((s8 *)arg2 + 4) == 0x14) {
            t = *(s32 *)((s8 *)arg2 + 0x18C) + 1;
            if (t != 0) {
                *(s8 *)((s8 *)arg0 + 0x175) = 1;
                ret = 1;
            } else {
                *(s8 *)((s8 *)arg0 + 0x175) = 0;
                ret = 0;
            }
        } else {
            *(s8 *)((s8 *)arg0 + 0x175) = 0;
            ret = 0;
        }
        break;
    default:
        *(s8 *)((s8 *)arg0 + 0x174) = 0;
        ret = 0;
        break;
    }
    return ret;
}
"#);
        let res = variants(&src, &cs("func_802C57D8"));
        assert!(res.len() >= 2);
        let combined = to_string(&res[0].1);
        assert!(!combined.contains("s32 t;"));
        assert!(!combined.contains("s32 ret;"));
        assert!(!combined.contains("break;"));
        assert!(!combined.contains("return ret;"));
        assert!(combined.contains("if (*(s32 *)((s8 *)arg2 + 0x18C) + 1)"));
        assert!(!combined.contains("!= 0"));
        assert!(combined.contains("return 1;"));
        assert!(combined.contains("return 0;"));
    }

    #[test]
    fn skips_when_ret_var_read_elsewhere() {
        let src = cs(r#"s32 func(s32 a) {
    s32 ret;
    switch (a) {
    case 1:
        ret = 1;
        break;
    default:
        ret = 0;
        break;
    }
    foo(ret);
    return ret;
}
"#);
        assert!(variants(&src, &cs("func")).is_empty());
    }
}
