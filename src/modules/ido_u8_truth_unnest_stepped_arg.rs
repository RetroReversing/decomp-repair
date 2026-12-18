//! Rust-only repair for IDO 7.1 `-O2` frame-slot inflation and call-argument scheduling:
//!
//! 1. **Bare `u8` truthiness (`if (arg1 != 0)` -> `if (arg1)`):** Under IDO 7.1 `-O2`, testing a
//!    `u8` parameter with `!= 0` followed by another comparison (`arg1 == 1`) promotes `u8 -> s32`
//!    in both checks and causes `uopt` to reserve a 4-byte CSE temp slot on the stack (inflating
//!    the frame by 8 bytes and shifting local arrays upward). Writing `if (arg1)` avoids the CSE
//!    slot while preserving `lbu` + `beqz` + `bne`.
//! 2. **Un-nesting repeated call-in-call arguments (`outer(inner(...), ...)` ->
//!    `t = inner(...); outer(t, ...);`):** Nested call expressions allocate an 8-byte compiler
//!    temp slot at the bottom of the frame under IDO 7.1. Un-nesting into an `s32` local eliminates
//!    that slot.
//! 3. **16-word (64-byte) paired `spXX` matrix array normalization & top-down declaration order:**
//!    When m2c splits two 64-byte (`0x40`) stack matrices (`hi_off - lo_off == 0x40`) into unequal
//!    word counts summing to 32 (e.g. `sp70[18]` + `sp30[14]`), normalize both to `[16]` and order
//!    higher-offset `spXX` arrays above scalar locals and the matrices below them.
//! 4. **Stepped constant call argument (`y = K1; ... call(a, y, c1); ... y -= (K1 - K2); call(a, y, c2);`):**
//!    When two calls to the same callee in a block take a call-result local as arg 0 and distinct
//!    small integer constants `K1`, `K2` as arg 1, computing `y -= (K1 - K2)` (or `+= (K2 - K1)`)
//!    between `t = inner(...)` and `callee(t, y, ...)` causes IDO `ugen`/`as1` to emit
//!    `addiu $a1, $zero, K2` between `lui $a2` and `addiu $a2, %lo` and place `move $a0, $v0` in
//!    the `jal` delay slot.
//!
//! Case: `aero-fighters-assaul` `func_802ABF54` (IDO 7.1 `-O2`, 364 insns):
//! - Saved best score 149 -> 140 (steps 1-3: exact `-0xc0` frame, `0x70`/`0x30`/`0xb8` slots)
//! - -> 0 (steps 1-4 combined: `y = 0x7D; ... y -= 0xD;`, byte-identical).

use super::aero_text::{match_close, text};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_u8_truth_unnest_stepped_arg",
    families: &["ido_u8_truth_unnest_stepped_arg"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_u8_truth_unnest_stepped_arg";
const STEP_LOCAL: &str = "__repair_step_y";
const MAX_STEP_PAIRS: usize = 6;

fn parse_int_lit(s: &str) -> Option<i64> {
    let t = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(rest) = t.strip_prefix("-0x").or_else(|| t.strip_prefix("-0X")) {
        i64::from_str_radix(rest, 16).ok().map(|v| -v)
    } else if let Some(rest) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(rest, 16).ok()
    } else {
        t.parse::<i64>().ok()
    }
}

fn sp_offset(ident: &str) -> Option<usize> {
    let hex = ident.strip_prefix("sp")?;
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    usize::from_str_radix(hex, 16).ok()
}

fn find_u8_params(src: &[char], opening: usize) -> Vec<String> {
    let close_paren = match src[..opening].iter().rposition(|&c| c == ')') {
        Some(p) => p,
        None => return vec![],
    };
    let mut depth = 0i32;
    let mut open_paren = None;
    for i in (0..=close_paren).rev() {
        match src[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    open_paren = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(op) = open_paren else { return vec![] };
    let params = text(src, op + 1, close_paren);
    let param_re = re(r"^(?:const\s+)?(?:u8|unsigned\s+char)\s+([A-Za-z_][A-Za-z0-9_]*)$");
    let mut out = Vec::new();
    for piece in params.split(',') {
        let p = piece.trim();
        let pc = cs(p);
        if let Some(m) = param_re.match_at(&pc, 0) {
            out.push(text(&pc, m[2].unwrap(), m[3].unwrap()));
        }
    }
    out
}

/// Rewrite `if (u8_param != 0)` -> `if (u8_param)` when `u8_param` is compared >= 2 times.
fn rewrite_u8_bare_truthiness(src: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(src, name)?;
    let params = find_u8_params(src, part.opening);
    if params.is_empty() {
        return None;
    }
    let mut edits = Vec::new();
    for p in &params {
        let uses = finditer(&re(&format!(r"\b{p}\b")), &part.clean, part.opening, part.end).len();
        if uses < 2 {
            continue;
        }
        let pat = re(&format!(r"\bif\s*\(\s*{p}\s*!=\s*0[uU]?\s*\)"));
        for m in finditer(&pat, &part.clean, part.opening, part.end) {
            edits.push((m[0].unwrap(), m[1].unwrap(), cs(&format!("if ({p})"))));
        }
    }
    if edits.is_empty() {
        return None;
    }
    Some(edit(src, &edits))
}

/// Find an `s32` / `int` / `u32` local variable already assigned from `inner_fn(...)` in the body,
/// or a standalone `s32 temp_*;` local, and un-nest all `outer(inner(...), rest);` statements.
fn unnest_repeated_call_arg(src: &[char], name: &[char]) -> Option<(Vec<char>, String)> {
    let part = view(src, name)?;
    let clean = &part.clean;
    let body_str = text(src, part.opening + 1, part.end);

    // Find candidate nested statements: `<indent><outer>(<inner>(<inner_args>), <rest>);`
    let stmt_re = re(r"(?m)^([ \t]*)([A-Za-z_][A-Za-z0-9_]*)\(([A-Za-z_][A-Za-z0-9_]*)\(");
    let body_chars = cs(&body_str);
    let mut nested_sites: Vec<(usize, usize, String, String, String, String, String)> = Vec::new();
    for m in finditer(&stmt_re, &body_chars, 0, body_chars.len()) {
        let line_start = m[0].unwrap();
        let indent = text(&body_chars, m[2].unwrap(), m[3].unwrap());
        let outer = text(&body_chars, m[4].unwrap(), m[5].unwrap());
        let inner = text(&body_chars, m[6].unwrap(), m[7].unwrap());
        if matches!(outer.as_str(), "if" | "while" | "for" | "switch" | "return") {
            continue;
        }
        let outer_open = m[5].unwrap(); // '(' of outer
        let inner_open = m[7].unwrap(); // '(' of inner
        let Some(inner_close) = match_close(&body_chars, inner_open) else {
            continue;
        };
        let Some(outer_close) = match_close(&body_chars, outer_open) else {
            continue;
        };
        // Check that `inner(...)` is followed by `, ` inside `outer(...)` and `outer(...)` ends with `;`
        let after_inner = text(&body_chars, inner_close + 1, outer_close);
        let Some(rest_args) = after_inner.trim_start().strip_prefix(',') else {
            continue;
        };
        let after_outer = body_chars.get(outer_close + 1).copied();
        if after_outer != Some(';') {
            continue;
        }
        // Check nothing else on the line after `;`
        let line_end = body_chars[outer_close + 2..]
            .iter()
            .position(|&c| c == '\n')
            .map(|p| outer_close + 2 + p)
            .unwrap_or(body_chars.len());
        if !text(&body_chars, outer_close + 2, line_end).trim().is_empty() {
            continue;
        }
        let inner_call = text(&body_chars, m[6].unwrap(), inner_close + 1);
        nested_sites.push((
            part.opening + 1 + line_start,
            part.opening + 1 + outer_close + 2,
            indent,
            outer,
            inner,
            inner_call,
            rest_args.trim_start().to_string(),
        ));
    }
    if nested_sites.is_empty() {
        return None;
    }

    // Pick the most frequent inner function that has at least 1 nested site.
    let target_inner = nested_sites[0].4.clone();
    let sites: Vec<_> = nested_sites
        .into_iter()
        .filter(|s| s.4 == target_inner)
        .collect();

    // Look for an existing `s32`/`u32`/`int` local already assigned from `target_inner(...)`
    let assign_re = re(&format!(
        r"\b([A-Za-z_][A-Za-z0-9_]*)\s*=\s*{target_inner}\s*\("
    ));
    let mut carrier = None;
    for m in finditer(&assign_re, clean, part.opening, part.end) {
        let v = text(clean, m[2].unwrap(), m[3].unwrap());
        let decl_re = re(&format!(r"(?m)^[ \t]*(?:s32|u32|int)\s+{v}\s*;"));
        if !finditer(&decl_re, clean, part.opening, part.end).is_empty() {
            carrier = Some(v);
            break;
        }
    }
    let carrier = carrier?;

    let mut edits = Vec::new();
    for (s, e, indent, outer, _inner, inner_call, rest_args) in sites {
        let repl = format!("{indent}{carrier} = {inner_call};\n{indent}{outer}({carrier}, {rest_args});");
        edits.push((s, e, cs(&repl)));
    }
    if edits.is_empty() {
        return None;
    }
    Some((edit(src, &edits), carrier))
}

#[derive(Clone, Debug)]
struct LocalDecl {
    line_idx: usize,
    indent: String,
    raw: String,
    ty: String,
    var: String,
    arr_len: Option<usize>,
    sp_off: Option<usize>,
}

fn parse_top_decls(body_lines: &[&str]) -> Vec<LocalDecl> {
    let arr_re = re(r"^([ \t]*)(s32|u32|f32|int|float)\s+([A-Za-z_][A-Za-z0-9_]*)\s*\[\s*(\d+)\s*\]\s*;$");
    let sca_re = re(r"^([ \t]*)(s32|u32|f32|int|float)\s+([A-Za-z_][A-Za-z0-9_]*)\s*;$");
    let mut out = Vec::new();
    for (idx, line) in body_lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !out.is_empty() {
                break;
            }
            continue;
        }
        let lc = cs(line);
        if let Some(m) = arr_re.match_at(&lc, 0) {
            let indent = text(&lc, m[2].unwrap(), m[3].unwrap());
            let ty = text(&lc, m[4].unwrap(), m[5].unwrap());
            let var = text(&lc, m[6].unwrap(), m[7].unwrap());
            let len = text(&lc, m[8].unwrap(), m[9].unwrap()).parse::<usize>().ok();
            let off = sp_offset(&var);
            out.push(LocalDecl {
                line_idx: idx,
                indent,
                raw: (*line).to_string(),
                ty,
                var,
                arr_len: len,
                sp_off: off,
            });
            continue;
        }
        if let Some(m) = sca_re.match_at(&lc, 0) {
            let indent = text(&lc, m[2].unwrap(), m[3].unwrap());
            let ty = text(&lc, m[4].unwrap(), m[5].unwrap());
            let var = text(&lc, m[6].unwrap(), m[7].unwrap());
            let off = sp_offset(&var);
            out.push(LocalDecl {
                line_idx: idx,
                indent,
                raw: (*line).to_string(),
                ty,
                var,
                arr_len: None,
                sp_off: off,
            });
            continue;
        }
        break;
    }
    out
}

/// Normalize paired 32-word `spXX` matrix arrays (e.g. `sp70[18]` + `sp30[14]` with `0x70 - 0x30 == 0x40`)
/// to `[16]` + `[16]`, and place any higher-offset `spXX` array above scalar locals and the matrices below.
fn normalize_paired_matrix_decls(src: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(src, name)?;
    let body = text(src, part.opening + 1, part.end);
    let mut lines: Vec<String> = body.split('\n').map(|s| s.to_string()).collect();
    let refs: Vec<&str> = lines.iter().map(|s| s.as_str()).collect();
    let decls = parse_top_decls(&refs);
    if decls.len() < 3 {
        return None;
    }

    // Find two spXX arrays whose offsets differ by 0x40 and whose lengths sum to 32 (but aren't both 16).
    let mut pair = None;
    for i in 0..decls.len() {
        for j in (i + 1)..decls.len() {
            let (Some(oi), Some(oj), Some(li), Some(lj)) = (
                decls[i].sp_off,
                decls[j].sp_off,
                decls[i].arr_len,
                decls[j].arr_len,
            ) else {
                continue;
            };
            if oi > oj && oi - oj == 0x40 && li + lj == 32 && (li != 16 || lj != 16) {
                pair = Some((i, j, oi));
                break;
            }
        }
        if pair.is_some() {
            break;
        }
    }
    let (hi_idx, lo_idx, hi_off) = pair?;

    let first_line = decls.first()?.line_idx;
    let last_line = decls.last()?.line_idx;

    let mut above_hi = Vec::new();
    let mut scalars = Vec::new();
    let mut rest = Vec::new();

    for (idx, d) in decls.iter().enumerate() {
        if idx == hi_idx || idx == lo_idx {
            continue;
        }
        if let Some(off) = d.sp_off {
            if off > hi_off {
                above_hi.push(d.raw.clone());
                continue;
            }
        }
        if d.arr_len.is_none() {
            scalars.push(d.raw.clone());
        } else {
            rest.push(d.raw.clone());
        }
    }

    let hi_d = &decls[hi_idx];
    let lo_d = &decls[lo_idx];
    let hi_new = format!("{}{} {}[16];", hi_d.indent, hi_d.ty, hi_d.var);
    let lo_new = format!("{}{} {}[16];", lo_d.indent, lo_d.ty, lo_d.var);

    let mut reordered = Vec::new();
    reordered.extend(above_hi);
    reordered.extend(scalars);
    reordered.push(hi_new);
    reordered.push(lo_new);
    reordered.extend(rest);

    if reordered.len() != (last_line - first_line + 1) {
        return None;
    }
    for (k, new_line) in reordered.into_iter().enumerate() {
        lines[first_line + k] = new_line;
    }
    let new_body = lines.join("\n");
    if new_body == body {
        return None;
    }
    Some(edit(src, &[(part.opening + 1, part.end, cs(&new_body))]))
}

/// Inline a single-assignment float-literal local (e.g. `f32 k_16p0; k_16p0 = 16.0f;`)
/// and replace its declaration slot with `s32 __repair_step_y;`, or insert `s32 __repair_step_y;`
/// after the first scalar local.
fn prepare_step_local(src: &[char], name: &[char]) -> Option<(Vec<char>, String)> {
    let part = view(src, name)?;
    let body = text(src, part.opening + 1, part.end);
    if body.contains(STEP_LOCAL) {
        return None;
    }
    let body_chars = cs(&body);

    // Check for a float-literal local: `f32 VAR;` + `VAR = <float_lit>;`
    let fdecl_re = re(r"(?m)^([ \t]*)(?:f32|float)\s+([A-Za-z_][A-Za-z0-9_]*)\s*;\s*\n");
    for m in finditer(&fdecl_re, &body_chars, 0, body_chars.len()) {
        let indent = text(&body_chars, m[2].unwrap(), m[3].unwrap());
        let var = text(&body_chars, m[4].unwrap(), m[5].unwrap());
        let assign_re = re(&format!(
            r"(?m)^[ \t]*{var}\s*=\s*([0-9]+\.[0-9]+[fF]?)\s*;\s*\n"
        ));
        let assigns = finditer(&assign_re, &body_chars, m[1].unwrap(), body_chars.len());
        if assigns.len() != 1 {
            continue;
        }
        let lit = text(&body_chars, assigns[0][2].unwrap(), assigns[0][3].unwrap());
        // Replace declaration with `s32 __repair_step_y;`, drop assignment, inline literal.
        let mut edits = vec![
            (
                part.opening + 1 + m[0].unwrap(),
                part.opening + 1 + m[1].unwrap(),
                cs(&format!("{indent}s32 {STEP_LOCAL};\n")),
            ),
            (
                part.opening + 1 + assigns[0][0].unwrap(),
                part.opening + 1 + assigns[0][1].unwrap(),
                vec![],
            ),
        ];
        let use_re = re(&format!(r"\b{var}\b"));
        for u in finditer(&use_re, &body_chars, assigns[0][1].unwrap(), body_chars.len()) {
            edits.push((
                part.opening + 1 + u[0].unwrap(),
                part.opening + 1 + u[1].unwrap(),
                cs(&lit),
            ));
        }
        return Some((edit(src, &edits), STEP_LOCAL.to_string()));
    }

    // Otherwise insert `s32 __repair_step_y;` right after the first scalar declaration (or at top).
    let lines: Vec<&str> = body.split('\n').collect();
    let decls = parse_top_decls(&lines);
    let insert_line = decls
        .iter()
        .find(|d| d.arr_len.is_none())
        .map(|d| d.line_idx + 1)
        .unwrap_or_else(|| decls.first().map(|d| d.line_idx).unwrap_or(1));
    let indent = decls
        .first()
        .map(|d| d.indent.clone())
        .unwrap_or_else(|| "    ".to_string());
    let mut out_lines: Vec<String> = lines.iter().map(|s| (*s).to_string()).collect();
    out_lines.insert(insert_line, format!("{indent}s32 {STEP_LOCAL};"));
    let new_body = out_lines.join("\n");
    Some((
        edit(src, &[(part.opening + 1, part.end, cs(&new_body))]),
        STEP_LOCAL.to_string(),
    ))
}

/// Emit stepped constant-argument local variants:
/// Given two calls `callee(carrier, K1, arg2_1)` and `callee(carrier, K2, arg2_2)` in the same
/// block (with `carrier = inner(...)` right before each), rewrite to:
/// `y = K1; carrier = inner(...); callee(carrier, y, arg2_1); ... carrier = inner(...); y -= D; callee(carrier, y, arg2_2);`
fn stepped_constant_arg_variants(src: &[char], name: &[char]) -> Vec<Vec<char>> {
    let Some(part) = view(src, name) else {
        return vec![];
    };
    let body = text(src, part.opening + 1, part.end);
    let lines: Vec<&str> = body.split('\n').collect();

    // Find lines matching `<indent><callee>(<var>, <int_lit>, <rest>);` preceded by `<indent><var> = <fn>(...);`
    let call_re = re(
        r"^([ \t]*)([A-Za-z_][A-Za-z0-9_]*)\(\s*([A-Za-z_][A-Za-z0-9_]*)\s*,\s*(-?(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*)\s*,\s*([^;\n]+)\)\s*;$",
    );
    let assign_re = re(r"^([ \t]*)([A-Za-z_][A-Za-z0-9_]*)\s*=\s*[A-Za-z_][A-Za-z0-9_]*\(");

    struct CallSite {
        line_idx: usize,
        indent: String,
        callee: String,
        carrier: String,
        k_val: i64,
        k_raw: String,
        rest: String,
        has_prev_assign: bool,
    }

    let mut sites = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let lc = cs(line);
        let Some(m) = call_re.match_at(&lc, 0) else {
            continue;
        };
        let indent = text(&lc, m[2].unwrap(), m[3].unwrap());
        let callee = text(&lc, m[4].unwrap(), m[5].unwrap());
        let carrier = text(&lc, m[6].unwrap(), m[7].unwrap());
        let k_raw = text(&lc, m[8].unwrap(), m[9].unwrap());
        let rest = text(&lc, m[10].unwrap(), m[11].unwrap());
        let Some(k_val) = parse_int_lit(&k_raw) else {
            continue;
        };
        let has_prev_assign = idx > 0 && {
            let prev = cs(lines[idx - 1]);
            assign_re
                .match_at(&prev, 0)
                .map(|pm| text(&prev, pm[4].unwrap(), pm[5].unwrap()) == carrier)
                .unwrap_or(false)
        };
        sites.push(CallSite {
            line_idx: idx,
            indent,
            callee,
            carrier,
            k_val,
            k_raw,
            rest,
            has_prev_assign,
        });
    }

    let mut out = Vec::new();
    let mut pairs_emitted = 0usize;
    for i in 0..sites.len() {
        for j in (i + 1)..sites.len() {
            let a = &sites[i];
            let b = &sites[j];
            if a.callee != b.callee
                || a.carrier != b.carrier
                || a.indent != b.indent
                || a.k_val == b.k_val
                || !b.has_prev_assign
            {
                continue;
            }
            // Same block (close together, no braces between them)
            if b.line_idx - a.line_idx > 6 {
                continue;
            }
            let between = &lines[a.line_idx + 1..b.line_idx];
            if between.iter().any(|l| l.contains('{') || l.contains('}')) {
                continue;
            }
            let diff = a.k_val - b.k_val;
            if diff.abs() > 0x200 {
                continue;
            }

            let Some((prepped, y_var)) = prepare_step_local(src, name) else {
                continue;
            };
            let Some(ppart) = view(&prepped, name) else {
                continue;
            };
            let pbody = text(&prepped, ppart.opening + 1, ppart.end);
            let mut plines: Vec<String> = pbody.split('\n').map(|s| s.to_string()).collect();

            // Re-locate `a` and `b` in `plines` by matching their exact call lines
            let a_call_str = lines[a.line_idx];
            let b_call_str = lines[b.line_idx];
            let Some(pa) = plines.iter().position(|l| l == a_call_str) else {
                continue;
            };
            let Some(pb) = plines[pa + 1..]
                .iter()
                .position(|l| l == b_call_str)
                .map(|off| pa + 1 + off)
            else {
                continue;
            };

            let step_stmt = if diff > 0 {
                format!("{}{y_var} -= 0x{:X};", b.indent, diff)
            } else {
                format!("{}{y_var} += 0x{:X};", b.indent, -diff)
            };
            let a_new = format!("{}{}({}, {y_var}, {});", a.indent, a.callee, a.carrier, a.rest);
            let b_new = format!("{}{}({}, {y_var}, {});", b.indent, b.callee, b.carrier, b.rest);
            let init_stmt = format!("{}{y_var} = {};", a.indent, a.k_raw);

            // Replace call lines and insert `y -= D;` right before `pb`, and `y = K1;` before `pa` (or its assign).
            plines[pb] = b_new;
            plines.insert(pb, step_stmt);
            plines[pa] = a_new;
            let init_pos = if a.has_prev_assign && pa > 0 { pa - 1 } else { pa };
            plines.insert(init_pos, init_stmt);

            let new_body = plines.join("\n");
            out.push(edit(&prepped, &[(ppart.opening + 1, ppart.end, cs(&new_body))]));
            pairs_emitted += 1;
            if pairs_emitted >= MAX_STEP_PAIRS {
                return out;
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    seen.insert(source.to_vec());

    let mut push = |cand: Vec<char>| {
        if seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // 1. Standalone u8 bare truthiness
    let bare = rewrite_u8_bare_truthiness(source, name);
    if let Some(ref b) = bare {
        push(b.clone());
    }

    // 2. Combined pipeline: bare truthiness -> un-nest call-in-call -> normalize paired 32-word spXX arrays
    let mut stage = bare.unwrap_or_else(|| source.to_vec());
    let mut changed = stage != source;
    if let Some((unnested, _carrier)) = unnest_repeated_call_arg(&stage, name) {
        stage = unnested;
        changed = true;
    }
    if let Some(normed) = normalize_paired_matrix_decls(&stage, name) {
        stage = normed;
        changed = true;
    }
    if changed {
        push(stage.clone());
    }

    // 3. Combined pipeline + stepped constant-arg local (reaches 149 -> 0 in one step on func_802ABF54)
    for stepped in stepped_constant_arg_variants(&stage, name) {
        push(stepped);
    }

    // 4. Standalone stepped constant-arg local on original source (reaches 140 -> 0 directly)
    if stage != source {
        for stepped in stepped_constant_arg_variants(source, name) {
            push(stepped);
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_u8_truth_unnest_stepped_arg.variants" => {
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

    #[test]
    fn rewrites_u8_truth_unnest_matrices_and_stepped_arg() {
        let src = cs(r#"void f(void *arg0, u8 arg1) {
    s32 temp_a0;
    f32 k_16p0;
    s32 spB8[2];
    s32 sp70[18];
    s32 sp30[14];

    k_16p0 = 16.0f;
    setup(sp70, k_16p0, 304.0f, 16.0f, 224.0f);
    id(sp30);
    if (arg1 != 0) {
        if (arg1 == 1) {
            temp_a0 = measure((s32) &S0, 0, 0x140);
            draw(temp_a0, 0xC4, &S1);
            draw(measure((s32) &S2, 0, 0x140), 0x79, &S3);
        }
    } else {
        draw(measure((s32) &S4, 0, 0x140), 0x7D, &S5);
        color(0U, (u8) spB8[0], 0U, 0xFFU);
        draw(measure((s32) &S6, 0, 0x140), 0x70, &S7);
    }
}
"#);
        let res = variants(&src, &cs("f"));
        assert!(res.len() >= 3, "expected standalone, combined, and stepped children; got {}", res.len());

        // Check combined + stepped child
        let has_full = res.iter().any(|(_, c)| {
            let s: String = c.iter().collect();
            s.contains("if (arg1) {")
                && s.contains("s32 spB8[2];\n    s32 temp_a0;\n    s32 __repair_step_y;\n    s32 sp70[16];\n    s32 sp30[16];")
                && s.contains("setup(sp70, 16.0f, 304.0f, 16.0f, 224.0f);")
                && s.contains("__repair_step_y = 0x7D;")
                && s.contains("__repair_step_y -= 0xD;")
                && s.contains("draw(temp_a0, __repair_step_y, &S7);")
                && !s.contains("draw(measure(")
        });
        assert!(has_full, "expected full combined+stepped child");
    }

    #[test]
    fn ignores_unrelated_function() {
        let src = cs("void f(s32 arg0) {\n    foo(arg0);\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
