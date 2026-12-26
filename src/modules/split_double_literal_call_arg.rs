//! Rust-only repair: collapse two consecutive 32-bit global call arguments loaded via a single
//! `lui $at, %hi(S); lw $r1, %lo(S)($at); lw $r2, %lo(S2)($at)` double-word literal load into
//! the single `double` literal whose 8 bytes `words[S]` holds, removing single-use stage locals
//! and updating the callee's prototype.
//!
//! Under MIPS O32 (especially IDO 7.1 varargs such as `uvEnvSet(6, 3, 0.995, 0)`), passing a
//! `double` literal in `$a2/$a3` emits one `lui $at, %hi(D_...)` followed by two `lw` loads
//! (`%lo(D_...)($at)` and `%lo(D_...+4)($at)`). m2c decompiles this as two separate 32-bit
//! `extern int` / `extern s32` globals passed as consecutive call arguments (sometimes via
//! single-use `*_stage` locals), so `double_literal_global` never fires (the symbol is not
//! declared `f64`/`double`) and IDO emits two separate `lui`s instead of one `lui $at`.
//! Replacing the pair with the 8-byte double literal from `words` and adjusting the callee
//! prototype closes `aero-fighters-assaul` `func_802D8898` from score 115 to 0.
//!
//! The same double written as immediates: `lui $a2, 0x4014` with a zero `$a3` is `5.0` in `$a2/$a3`, which a draft
//! writes as the two integer literals `f(id, 1, 0x40140000, 0, 0)`. The pair in the third and fourth argument words
//! becomes the literal (`f(id, 1, 5.0, 0)`) when the target loads that high half into `$a2` and the halves decode to
//! a plain decimal; the prototype is handled as for the loaded pair. IDO then writes the low half as
//! `addiu $a3, $zero, 0` where the integer `0` was `move $a3, $zero` (`aero-fighters-assaul`, ido-7.1-ncc -O2,
//! 200 to 0).
use std::collections::HashSet;

use super::aero_text::{match_close, split_top, text, trim_span};
use super::csource::{splitlines, strip};
use super::double_literal_global::literal;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::wave3_m_util::sub;
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "split_double_literal_call_arg",
    families: &["split_double_literal_call_arg"],
    needs: &["source", "name", "asm", "words"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "split_double_literal_call_arg";
const MAX_CHILDREN: usize = 8;

fn esc_str(s: &str) -> String {
    escape(&cs(s)).iter().collect()
}

fn strip_parens(s: &str) -> &str {
    let mut t = s.trim();
    loop {
        if !(t.starts_with('(') && t.ends_with(')')) {
            break;
        }
        let mut depth = 0i32;
        let mut wraps = true;
        for (i, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i + ch.len_utf8() < t.len() {
                        wraps = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps {
            t = t[1..t.len() - 1].trim();
        } else {
            break;
        }
    }
    t
}

/// Find `(sym_hi, sym_lo)` pairs loaded by `lui $at, %hi(sym_hi); lw $r1, %lo(sym_hi)($at); lw $r2, %lo(sym_lo)($at)`.
fn find_asm_double_pairs(asm: &[char]) -> Vec<(String, String)> {
    let comment = re(r"/\*.*?\*/");
    let codes: Vec<Text> = splitlines(asm)
        .into_iter()
        .map(|line| strip(&sub(&comment, &cs(" "), line, 0)).to_vec())
        .filter(|c| {
            !c.is_empty()
                && c.last() != Some(&':')
                && !c.starts_with(&cs("."))
                && !c.starts_with(&cs("glabel"))
        })
        .collect();

    let hi_re = re(r"^lui\s+\$at\s*,\s*%hi\(\s*([A-Za-z_]\w*)\s*\)$");
    let lw_re = re(r"^lw\s+\$\w+\s*,\s*%lo\(\s*([A-Za-z_]\w*)\s*\)\s*\(\s*\$at\s*\)$");

    let mut out = vec![];
    let mut seen = HashSet::new();
    for win in codes.windows(3) {
        let Some(hm) = hi_re.match_at(&win[0], 0) else {
            continue;
        };
        let Some(m1) = lw_re.match_at(&win[1], 0) else {
            continue;
        };
        let Some(m2) = lw_re.match_at(&win[2], 0) else {
            continue;
        };
        let sym_hi = text(&win[0], hm[2].unwrap(), hm[3].unwrap());
        let sym_1 = text(&win[1], m1[2].unwrap(), m1[3].unwrap());
        let sym_2 = text(&win[2], m2[2].unwrap(), m2[3].unwrap());
        if sym_hi == sym_1 && sym_2 != sym_hi && seen.insert((sym_hi.clone(), sym_2.clone())) {
            out.push((sym_hi, sym_2));
        }
    }
    out
}

struct StageLocal {
    var_name: String,
    assign_span: (usize, usize),
    decl_span: Option<(usize, usize)>,
}

/// If `arg` is either `sym` directly or a single-use stage local `v = sym;`, return `Some(stage_info)`.
fn match_sym_or_stage(
    arg: &str,
    sym: &str,
    clean: &[char],
    body_start: usize,
    body_end: usize,
) -> Option<Option<StageLocal>> {
    let bare = strip_parens(arg);
    if bare == sym {
        return Some(None);
    }
    if bare.is_empty()
        || !bare
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        || bare.chars().next().unwrap().is_ascii_digit()
    {
        return None;
    }
    let sym_e = esc_str(sym);
    let var_e = esc_str(bare);
    let assign_re = re_m(&format!(
        r"^[ \t]*{var_e}[ \t]*=[ \t]*{sym_e}[ \t]*;\r?\n?"
    ));
    let assigns = finditer(&assign_re, clean, body_start, body_end);
    if assigns.len() != 1 {
        return None;
    }
    let assign_span = (assigns[0][0].unwrap(), assigns[0][1].unwrap());

    let decl_re = re_m(&format!(
        r"^[ \t]*(?:int|s32|u32|unsigned\s+int|signed\s+int|long|unsigned\s+long)[ \t]+{var_e}[ \t]*;\r?\n?"
    ));
    let decl_span = finditer(&decl_re, clean, body_start, body_end)
        .into_iter()
        .next()
        .map(|d| (d[0].unwrap(), d[1].unwrap()));

    let refs = finditer(&re(&format!(r"\b{var_e}\b")), clean, body_start, body_end).len();
    let expected = if decl_span.is_some() { 3 } else { 2 };
    if refs != expected {
        return None;
    }

    Some(Some(StageLocal {
        var_name: bare.to_string(),
        assign_span,
        decl_span,
    }))
}

/// If `sym` is only referenced in its `extern <int-type> sym;` declaration(s) and nowhere else in `remaining`,
/// return the extern declaration spans to remove.
fn unused_extern_decl(
    clean: &[char],
    before: usize,
    body_start: usize,
    body_end: usize,
    sym: &str,
    consumed_uses_in_body: usize,
) -> Option<(usize, usize)> {
    let sym_e = esc_str(sym);
    let decl_re = re_m(&format!(
        r"^[ \t]*extern[ \t]+(?:int|s32|u32|unsigned\s+int|signed\s+int|long|unsigned\s+long)[ \t]+{sym_e}[ \t]*;\r?\n?"
    ));
    let decls = finditer(&decl_re, clean, 0, before);
    if decls.len() != 1 {
        return None;
    }
    let total_refs = finditer(&re(&format!(r"\b{sym_e}\b")), clean, 0, clean.len()).len();
    let body_refs = finditer(&re(&format!(r"\b{sym_e}\b")), clean, body_start, body_end).len();
    if total_refs == 1 + body_refs && body_refs == consumed_uses_in_body {
        Some((decls[0][0].unwrap(), decls[0][1].unwrap()))
    } else {
        None
    }
}

struct CalleeProto {
    span: (usize, usize),
    ret_ty: String,
    params: Vec<String>,
}

fn find_callee_proto(clean: &[char], before: usize, callee: &str) -> Option<CalleeProto> {
    let callee_e = esc_str(callee);
    let proto_re = re_m(&format!(
        r"^[ \t]*((?:extern[ \t]+)?(?:const[ \t]+)?[A-Za-z_]\w*(?:[ \t]+\*|[ \t]+)?)[ \t]*{callee_e}[ \t]*\("
    ));
    for m in finditer(&proto_re, clean, 0, before) {
        let open = m[1].unwrap() - 1;
        let Some(close) = match_close(clean, open) else {
            continue;
        };
        let mut after = close + 1;
        while after < before && clean[after].is_whitespace() {
            after += 1;
        }
        if after >= before || clean[after] != ';' {
            continue;
        }
        let ret_ty = text(clean, m[2].unwrap(), m[3].unwrap()).trim().to_string();
        let inner = text(clean, open + 1, close);
        let params: Vec<String> = if inner.trim().is_empty() {
            vec![]
        } else {
            split_top(clean, open + 1, close, ",")
                .into_iter()
                .map(|(a, b)| text(clean, a, b).trim().to_string())
                .collect()
        };
        return Some(CalleeProto {
            span: (m[0].unwrap(), after + 1),
            ret_ty,
            params,
        });
    }
    None
}

/// The children of one collapsed pair: the callee's prototype made variadic or given an `f64` parameter when it
/// lists one parameter per argument word, otherwise left as it is.
#[allow(clippy::too_many_arguments)]
fn push_children(
    source: &[char],
    clean: &[char],
    before: usize,
    callee: &str,
    argc: usize,
    pair_k: usize,
    base_edits: &[Edit],
    out: &mut Vec<(String, Text)>,
    seen: &mut HashSet<Text>,
) {
    if let Some(proto) = find_callee_proto(clean, before, callee) {
        if proto.params.len() == argc && !proto.params.iter().any(|p| p == "...") {
            // Variant 1: varargs prototype (e.g. `s32 func(s32, ...);`) when pair_k >= 1.
            if pair_k >= 1 {
                let first_param = &proto.params[0];
                let mut v_edits = base_edits.to_vec();
                v_edits.push((
                    proto.span.0,
                    proto.span.1,
                    cs(&format!("{} {callee}({first_param}, ...);", proto.ret_ty)),
                ));
                let cand = edit(source, &v_edits);
                if seen.insert(cand.clone()) {
                    out.push((FAMILY.to_string(), cand));
                }
            }
            // Variant 2: fixed prototype replacing params[k], params[k+1] with `f64`.
            let mut new_params = Vec::with_capacity(proto.params.len() - 1);
            new_params.extend_from_slice(&proto.params[..pair_k]);
            new_params.push("f64".to_string());
            new_params.extend_from_slice(&proto.params[pair_k + 2..]);
            let mut f_edits = base_edits.to_vec();
            f_edits.push((
                proto.span.0,
                proto.span.1,
                cs(&format!("{} {callee}({});", proto.ret_ty, new_params.join(", "))),
            ));
            let cand = edit(source, &f_edits);
            if seen.insert(cand.clone()) {
                out.push((FAMILY.to_string(), cand));
            }
            return;
        }
    }
    // K&R, already varargs, or no prototype: keep it as it is.
    let cand = edit(source, base_edits);
    if seen.insert(cand.clone()) {
        out.push((FAMILY.to_string(), cand));
    }
}

/// The high halves the target loads into `$a2` as an immediate with nothing added: `lui $a2, 0x4014` (also spelled
/// `(0x40140000 >> 16)`) not followed by an `ori`/`addiu` of `$a2`.
fn find_asm_immediate_highs(asm: &[char]) -> HashSet<u32> {
    let comment = re(r"/\*.*?\*/");
    let codes: Vec<String> = splitlines(asm)
        .into_iter()
        .map(|line| {
            let c = strip(&sub(&comment, &cs(" "), line, 0)).to_vec();
            text(&c, 0, c.len())
        })
        .filter(|c| !c.is_empty())
        .collect();
    let mut out = HashSet::new();
    for (i, code) in codes.iter().enumerate() {
        let mut words = code.split_whitespace();
        if words.next() != Some("lui") || words.next() != Some("$a2,") {
            continue;
        }
        let rest: String = words.collect::<Vec<_>>().join(" ");
        let (digits, shifted) = match rest.strip_prefix('(').and_then(|r| r.strip_suffix(">> 16)")) {
            Some(inner) => (inner.trim().to_string(), true),
            None => (rest.clone(), false),
        };
        let Some(hex) = digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) else {
            continue;
        };
        let Ok(value) = u32::from_str_radix(hex, 16) else {
            continue;
        };
        let high = if shifted { value >> 16 } else { value };
        if high == 0 || high > 0xFFFF {
            continue;
        }
        let low_added = codes[i + 1..].iter().take(3).any(|next| {
            let mut w = next.split_whitespace();
            matches!(w.next(), Some("ori") | Some("addiu")) && w.next() == Some("$a2,") && w.next() == Some("$a2,")
        });
        if !low_added {
            out.insert(high);
        }
    }
    out
}

/// An integer literal's value: `0x40140000`, `0`, `5U`.
fn integer_literal(arg: &str) -> Option<u64> {
    let bare = strip_parens(arg).trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(hex) = bare.strip_prefix("0x").or_else(|| bare.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).ok();
    }
    if bare.is_empty() || !bare.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    bare.parse::<u64>().ok()
}

/// The pair `0x40140000, 0` in the third and fourth argument words of a call, as the double it is.
#[allow(clippy::too_many_arguments)]
fn immediate_pairs(
    source: &[char],
    clean: &[char],
    opening: usize,
    end: usize,
    fname: &str,
    highs: &HashSet<u32>,
    out: &mut Vec<(String, Text)>,
    seen: &mut HashSet<Text>,
) {
    for m in finditer(&re(r"\b([A-Za-z_]\w*)\s*\("), clean, opening, end) {
        let callee = text(clean, m[2].unwrap(), m[3].unwrap());
        if callee == fname
            || callee.starts_with("M2C_")
            || matches!(callee.as_str(), "if" | "while" | "switch" | "for" | "return" | "sizeof")
        {
            continue;
        }
        let open = m[1].unwrap() - 1;
        let Some(close) = match_close(clean, open) else {
            continue;
        };
        let args = split_top(clean, open + 1, close, ",");
        // The pair is `$a2/$a3`: the third and fourth words, after two one-word arguments.
        if args.len() < 4 {
            continue;
        }
        let (a0, b0) = trim_span(clean, args[2].0, args[2].1);
        let (a1, b1) = trim_span(clean, args[3].0, args[3].1);
        let (Some(high), Some(low)) = (integer_literal(&text(clean, a0, b0)), integer_literal(&text(clean, a1, b1))) else {
            continue;
        };
        if high > 0xFFFF_FFFF || low > 0xFFFF_FFFF || high & 0xFFFF != 0 || !highs.contains(&((high >> 16) as u32)) {
            continue;
        }
        let Some(lit) = literal(((high as i128) << 32) | low as i128) else {
            continue;
        };
        // A plain decimal only (`5.0`, `0.995`): a long tail is an integer that happens to decode.
        if lit.len() > 10 {
            continue;
        }
        let base_edits: Vec<Edit> = vec![(a0, b1, cs(&lit))];
        push_children(source, clean, opening, &callee, args.len(), 2, &base_edits, out, seen);
        if out.len() >= MAX_CHILDREN {
            return;
        }
    }
}

pub fn variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    words: &[(Text, i128)],
) -> Vec<(String, Text)> {
    if asm.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let fname = text(name, 0, name.len());

    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: HashSet<Text> = HashSet::new();
    let highs = find_asm_immediate_highs(asm);
    if !highs.is_empty() {
        immediate_pairs(source, clean, part.opening, part.end, &fname, &highs, &mut out, &mut seen);
    }

    let pairs = find_asm_double_pairs(asm);
    if pairs.is_empty() || words.is_empty() || out.len() >= MAX_CHILDREN {
        return out;
    }

    let mut resolved: Vec<(String, String, String)> = vec![];
    for (sym_hi, sym_lo) in pairs {
        let hi_chars = cs(&sym_hi);
        let Some((_, word)) = words.iter().find(|(s, _)| *s == hi_chars) else {
            continue;
        };
        let Some(lit) = literal(*word) else {
            continue;
        };
        resolved.push((sym_hi, sym_lo, lit));
    }
    if resolved.is_empty() {
        return out;
    }

    for (sym_hi, sym_lo, lit) in &resolved {
        for m in finditer(&re(r"\b([A-Za-z_]\w*)\s*\("), clean, part.opening, part.end) {
            let callee = text(clean, m[2].unwrap(), m[3].unwrap());
            if callee == fname
                || callee.starts_with("M2C_")
                || matches!(
                    callee.as_str(),
                    "if" | "while" | "switch" | "for" | "return" | "sizeof"
                )
            {
                continue;
            }
            let open = m[1].unwrap() - 1;
            let Some(close) = match_close(clean, open) else {
                continue;
            };
            let args = split_top(clean, open + 1, close, ",");
            if args.len() < 2 {
                continue;
            }

            let mut found = None;
            for k in 0..args.len() - 1 {
                let (a0, b0) = trim_span(clean, args[k].0, args[k].1);
                let (a1, b1) = trim_span(clean, args[k + 1].0, args[k + 1].1);
                let s0 = text(clean, a0, b0);
                let s1 = text(clean, a1, b1);
                let Some(st0) = match_sym_or_stage(&s0, sym_hi, clean, part.opening, part.end)
                else {
                    continue;
                };
                let Some(st1) = match_sym_or_stage(&s1, sym_lo, clean, part.opening, part.end)
                else {
                    continue;
                };
                if let (Some(l0), Some(l1)) = (&st0, &st1) {
                    if l0.var_name == l1.var_name {
                        continue;
                    }
                }
                found = Some((k, a0, b1, st0, st1));
                break;
            }
            let Some((pair_k, pair_start, pair_end, st0, st1)) = found else {
                continue;
            };

            let mut base_edits: Vec<Edit> = vec![(pair_start, pair_end, cs(lit))];
            for st in [&st0, &st1].into_iter().flatten() {
                base_edits.push((st.assign_span.0, st.assign_span.1, vec![]));
                if let Some(dspan) = st.decl_span {
                    base_edits.push((dspan.0, dspan.1, vec![]));
                }
            }
            if let Some(ext0) = unused_extern_decl(clean, part.opening, part.opening, part.end, sym_hi, 1) {
                base_edits.push((ext0.0, ext0.1, vec![]));
            }
            if let Some(ext1) = unused_extern_decl(clean, part.opening, part.opening, part.end, sym_lo, 1) {
                base_edits.push((ext1.0, ext1.1, vec![]));
            }

            push_children(source, clean, part.opening, &callee, args.len(), pair_k, &base_edits, &mut out, &mut seen);

            if out.len() >= MAX_CHILDREN {
                return out;
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "split_double_literal_call_arg.variants" => {
            let words: Vec<(Text, i128)> = if a[3] == "none" || a[3] == "[]" {
                vec![]
            } else {
                items(a[3])
                    .iter()
                    .filter_map(|p| {
                        let kv = items(p);
                        if kv.len() == 2 {
                            kv[1].parse::<i128>().ok().map(|v| (text(kv[0]), v))
                        } else {
                            None
                        }
                    })
                    .collect()
            };
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &words);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapses_staged_split_double_literal_call_arg() {
        let src = "\
s32 func_80205E0C(s32, s32);
s32 func_8021CEF8(s32, s32, s32, s32, s32);
extern int D_803435B8;
extern int D_803435BC;
s32 func_802D8898(void *arg0)
{
  int D_803435B8_stage;
  int D_803435BC_stage;
  func_80205E0C(0, 6);
  D_803435B8_stage = D_803435B8;
  D_803435BC_stage = D_803435BC;
  func_8021CEF8(6, 3, D_803435B8_stage, D_803435BC_stage, 0);
  return 1;
}
";
        let asm = "\
jal func_80205E0C
sw $t8, 0x7168($v0)
lui $at, %hi(D_803435B8)
lw $a2, %lo(D_803435B8)($at)
lw $a3, %lo(D_803435BC)($at)
addiu $a0, $zero, 0x6
addiu $a1, $zero, 0x3
jal func_8021CEF8
";
        let words = vec![(cs("D_803435B8"), 0x3FEF_D70A_3D70_A3D7i128)];
        let res = variants(&cs(src), &cs("func_802D8898"), &cs(asm), &words);
        assert_eq!(res.len(), 2);
        let first: String = res[0].1.iter().collect();
        assert!(
            first.contains("s32 func_8021CEF8(s32, ...);")
                && first.contains("func_8021CEF8(6, 3, 0.995, 0);")
                && !first.contains("D_803435B8_stage")
                && !first.contains("D_803435BC_stage")
                && !first.contains("extern int D_803435B8")
                && !first.contains("extern int D_803435BC"),
            "{first}"
        );
        let second: String = res[1].1.iter().collect();
        assert!(
            second.contains("s32 func_8021CEF8(s32, s32, f64, s32);")
                && second.contains("func_8021CEF8(6, 3, 0.995, 0);"),
            "{second}"
        );
    }

    #[test]
    fn collapses_direct_split_double_literal_call_arg() {
        let src = "\
void log_fn();
extern s32 D_80100000;
extern s32 D_80100004;
void foo(void)
{
  log_fn(1, 2, D_80100000, D_80100004);
}
";
        let asm = "\
lui $at, %hi(D_80100000)
lw $a2, %lo(D_80100000)($at)
lw $a3, %lo(D_80100004)($at)
jal log_fn
";
        let words = vec![(cs("D_80100000"), 0x3FF8_0000_0000_0000i128)];
        let res = variants(&cs(src), &cs("foo"), &cs(asm), &words);
        assert_eq!(res.len(), 1);
        let first: String = res[0].1.iter().collect();
        assert!(
            first.contains("log_fn(1, 2, 1.5);")
                && !first.contains("extern s32 D_80100000")
                && !first.contains("extern s32 D_80100004"),
            "{first}"
        );
    }

    #[test]
    fn skips_without_asm_double_pair() {
        let src = "\
s32 f(s32, s32, s32, s32);
extern int D_803435B8;
extern int D_803435BC;
void g(void) { f(1, 2, D_803435B8, D_803435BC); }
";
        let asm = "\
lui $a2, %hi(D_803435B8)
lw $a2, %lo(D_803435B8)($a2)
lui $a3, %hi(D_803435BC)
lw $a3, %lo(D_803435BC)($a3)
";
        let words = vec![(cs("D_803435B8"), 0x3FEF_D70A_3D70_A3D7i128)];
        let res = variants(&cs(src), &cs("g"), &cs(asm), &words);
        assert!(res.is_empty());
    }

    #[test]
    fn immediate_pair_in_a2_a3_is_the_double() {
        let src = "\
void set_props(int, ...);
void g(int id)
{
  set_props(id, 1, 0x40140000, 0, 0);
  set_props(id, 2, 0, 0);
}
";
        let asm = "\
addiu $a1, $zero, 0x1
lui $a2, (0x40140000 >> 16)
addiu $a3, $zero, 0x0
jal set_props
sw $zero, 0x10($sp)
";
        let res = variants(&cs(src), &cs("g"), &cs(asm), &[]);
        assert_eq!(res.len(), 1);
        let first: String = res[0].1.iter().collect();
        assert!(
            first.contains("set_props(id, 1, 5.0, 0);")
                && first.contains("set_props(id, 2, 0, 0);")
                && first.contains("void set_props(int, ...);"),
            "{first}"
        );
        // A fixed prototype of one parameter per word: variadic, or an f64 parameter.
        let fixed = src.replace("void set_props(int, ...);", "void set_props(s32, s32, s32, s32, s32);");
        let res = variants(&cs(&fixed), &cs("g"), &cs("lui $a2, 0x4014\njal set_props\n"), &[]);
        assert_eq!(res.len(), 2);
        let second: String = res[1].1.iter().collect();
        assert!(second.contains("void set_props(s32, s32, f64, s32);"), "{second}");
    }

    #[test]
    fn immediate_pair_declines_without_the_target_or_the_shape() {
        let src = "\
void set_props(int, ...);
void g(int id)
{
  set_props(id, 1, 0x40140000, 0, 0);
}
";
        // The target never loads that high half into $a2.
        assert!(variants(&cs(src), &cs("g"), &cs("lui $a1, 0x4014\njal set_props\n"), &[]).is_empty());
        // The high half has a low part added: an integer or an address.
        assert!(variants(&cs(src), &cs("g"), &cs("lui $a2, 0x4014\nori $a2, $a2, 0x1234\njal set_props\n"), &[]).is_empty());
        // Not the third and fourth words, and a value that is no plain decimal.
        let other = src.replace("id, 1, 0x40140000, 0, 0", "id, 0x40140000, 0, 0, 0");
        assert!(variants(&cs(&other), &cs("g"), &cs("lui $a2, 0x4014\njal set_props\n"), &[]).is_empty());
        let odd = src.replace("0x40140000, 0, 0", "0x12340000, 0, 0");
        assert!(variants(&cs(&odd), &cs("g"), &cs("lui $a2, 0x1234\njal set_props\n"), &[]).is_empty());
    }
}
