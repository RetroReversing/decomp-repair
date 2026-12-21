//! Rust-only repair: assign a float literal `K` to a local inside a preceding call argument
//! (`call(..., v = K);`) and multiply `v * M` afterwards instead of `K * (0, M)` or a `k = M`
//! local.
//!
//! Hypothesis (observed on `ido-7.1 -O2 -mips2` without compiler source): when a function passes
//! a float constant `K` (e.g. `1.0f`) to a call and then multiplies `K * M` (e.g. `1.0f * 255.0f`)
//! at runtime, writing `v = K; ... v * M` after the call lets IDO fold the constant product, while
//! `K * (0, M)` or `k = M; ... k * K` prevents folding but evaluates `M` (`lui 0x437f`) into `$f6`
//! before `K` (`lui 0x3f80`) into `$f8`. Assigning `v = K` inside the preceding call argument
//! prevents constant folding, loads `K` first into `$f6` and `M` second into `$f8`, and gives IDO
//! a single 4-byte local so a `0x28` frame places a CSE spill at `0x20($sp)` instead of `0x24($sp)`
//! (`aero-fighters-assaul` `func_8031FF28`, `ido-7.1 -O2 -mips2`, score 22 -> 0).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::{cs, escape, RustRepairMeta};
use std::collections::HashSet;

const FAMILY: &str = "ido_call_arg_float_const_assign";
const LIMIT: usize = 6;
const FLOAT_LIT: &str = r"-?[0-9]+\.[0-9]+[fF]";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 118,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn line_span_with_newline(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let mut s = start;
    while s > 0 && source[s - 1] != '\n' {
        s -= 1;
    }
    let mut e = end;
    if e < source.len() && source[e] == '\n' {
        e += 1;
    }
    (s, e)
}

fn decl_insert_pos(source: &[char], opening: usize) -> (usize, String) {
    let mut pos = opening + 1;
    if pos < source.len() && source[pos] == '\n' {
        pos += 1;
    }
    let mut indent = String::new();
    let mut i = pos;
    while i < source.len() && (source[i] == ' ' || source[i] == '\t') {
        indent.push(source[i]);
        i += 1;
    }
    if indent.is_empty() {
        indent = "    ".to_string();
    }
    (pos, indent)
}

fn find_call_arg_literal(
    clean: &[char],
    body_start: usize,
    limit: usize,
    lit: &str,
) -> Option<(usize, usize)> {
    let esc: String = escape(&cs(lit)).into_iter().collect();
    let pat = re(&format!(r"[(,]\s*({esc})\s*[),]"));
    let mut last = None;
    for m in finditer(&pat, clean, body_start, limit) {
        let (ls, le) = span(&m, 1);
        // Make sure this literal is on a statement containing a call `( ... );`
        let line_s = clean[..ls].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let line_e = clean[le..]
            .iter()
            .position(|&c| c == '\n')
            .map_or(clean.len(), |p| le + p);
        let line: String = clean[line_s..line_e].iter().collect();
        let trimmed = line.trim();
        if trimmed.starts_with("if")
            || trimmed.starts_with("while")
            || trimmed.starts_with("for")
            || trimmed.starts_with("switch")
            || !trimmed.ends_with(';')
        {
            continue;
        }
        last = Some((ls, le));
    }
    last
}

fn find_unused_scalar_decl(
    source: &[char],
    clean: &[char],
    body_start: usize,
    body_end: usize,
) -> Option<(usize, usize, String)> {
    let decl_re = re(&format!(
        r"(?m)^([ \t]*)(?:s32|u32|int|f32|float)[ \t]+({IDENT})[ \t]*;"
    ));
    let body = &clean[body_start..body_end];
    for m in finditer(&decl_re, body, 0, body.len()) {
        let indent: String = group(body, &m, 1).iter().collect();
        let var: String = group(body, &m, 2).iter().collect();
        let esc: String = escape(&cs(&var)).into_iter().collect();
        let mentions = finditer(&re(&format!(r"\b{esc}\b")), body, 0, body.len());
        if mentions.len() == 1 {
            let (ms, me) = span(&m, 0);
            let (ls, le) = line_span_with_newline(source, body_start + ms, body_start + me);
            return Some((ls, le, indent));
        }
    }
    None
}

fn pick_fresh_name(clean: &[char], body_start: usize, body_end: usize) -> String {
    let body: String = clean[body_start..body_end].iter().collect();
    for cand in ["__ido_fconst", "__ido_fconst1", "__ido_fconst2"] {
        if !body.contains(cand) {
            return cand.to_string();
        }
    }
    "__ido_fconst_x".to_string()
}

fn try_comma_mul_rewrites(
    source: &[char],
    clean: &[char],
    opening: usize,
    body_start: usize,
    body_end: usize,
    seen: &mut HashSet<Vec<char>>,
    out: &mut Vec<(Vec<char>, Vec<char>)>,
) {
    let body = &clean[body_start..body_end];
    // Match `K * (0, M)` or `(0, M) * K` where K is a float literal (or `(f32)1.0`).
    let pat_km = re(&format!(
        r"((?:{FLOAT_LIT})|\(\s*(?:f32|float)\s*\)\s*1\.0)\s*\*\s*\(\s*0\s*,\s*({FLOAT_LIT})\s*\)"
    ));
    let pat_mk = re(&format!(
        r"\(\s*0\s*,\s*({FLOAT_LIT})\s*\)\s*\*\s*((?:{FLOAT_LIT})|\(\s*(?:f32|float)\s*\)\s*1\.0)"
    ));

    // Collect distinct (k_lit, m_lit) pairs and all their spans.
    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut hits: Vec<(usize, usize, String, String)> = Vec::new();
    for m in finditer(&pat_km, body, 0, body.len()) {
        let (s, e) = span(&m, 0);
        let k_raw: String = group(body, &m, 1).iter().collect();
        let m_lit: String = group(body, &m, 2).iter().collect();
        let k_lit = if k_raw.contains("1.0") && !k_raw.ends_with(['f', 'F']) {
            "1.0f".to_string()
        } else {
            k_raw.trim().to_string()
        };
        if !pairs.iter().any(|(a, b)| a == &k_lit && b == &m_lit) {
            pairs.push((k_lit.clone(), m_lit.clone()));
        }
        hits.push((body_start + s, body_start + e, k_lit, m_lit));
    }
    for m in finditer(&pat_mk, body, 0, body.len()) {
        let (s, e) = span(&m, 0);
        let m_lit: String = group(body, &m, 1).iter().collect();
        let k_raw: String = group(body, &m, 2).iter().collect();
        let k_lit = if k_raw.contains("1.0") && !k_raw.ends_with(['f', 'F']) {
            "1.0f".to_string()
        } else {
            k_raw.trim().to_string()
        };
        if !pairs.iter().any(|(a, b)| a == &k_lit && b == &m_lit) {
            pairs.push((k_lit.clone(), m_lit.clone()));
        }
        hits.push((body_start + s, body_start + e, k_lit, m_lit));
    }

    let fresh = pick_fresh_name(clean, body_start, body_end);
    let (ins_pos, ins_indent) = decl_insert_pos(source, opening);
    let unused_decl = find_unused_scalar_decl(source, clean, body_start, body_end);

    for (k_lit, m_lit) in pairs {
        if out.len() >= LIMIT {
            break;
        }
        let matching: Vec<(usize, usize)> = hits
            .iter()
            .filter(|(_, _, k, m)| k == &k_lit && m == &m_lit)
            .map(|&(s, e, _, _)| (s, e))
            .collect();
        let Some(&(first_use, _)) = matching.iter().min_by_key(|&&(s, _)| s) else {
            continue;
        };
        let Some((arg_s, arg_e)) = find_call_arg_literal(clean, body_start, first_use, &k_lit)
        else {
            continue;
        };

        // 1. Replace an unused scalar local declaration if present (keeps exact frame size).
        if let Some((u_s, u_e, ref u_indent)) = unused_decl {
            let mut edits: Vec<Edit> = vec![
                (u_s, u_e, cs(&format!("{u_indent}f32 {fresh};\n"))),
                (arg_s, arg_e, cs(&format!("{fresh} = {k_lit}"))),
            ];
            for &(ms, me) in &matching {
                if ms > arg_e {
                    edits.push((ms, me, cs(&format!("{fresh} * {m_lit}"))));
                }
            }
            edits.sort_by_key(|(s, e, _)| (*s, *e));
            let cand = edit(source, &edits);
            if cand != source && seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand));
            }
        }

        // 2. Insert a new `f32` local declaration at the top of the function body.
        if out.len() < LIMIT {
            let mut edits: Vec<Edit> = vec![
                (ins_pos, ins_pos, cs(&format!("{ins_indent}f32 {fresh};\n"))),
                (arg_s, arg_e, cs(&format!("{fresh} = {k_lit}"))),
            ];
            for &(ms, me) in &matching {
                if ms > arg_e {
                    edits.push((ms, me, cs(&format!("{fresh} * {m_lit}"))));
                }
            }
            edits.sort_by_key(|(s, e, _)| (*s, *e));
            let cand = edit(source, &edits);
            if cand != source && seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand));
            }
        }
    }
}

fn try_float_local_rewrites(
    source: &[char],
    clean: &[char],
    body_start: usize,
    body_end: usize,
    seen: &mut HashSet<Vec<char>>,
    out: &mut Vec<(Vec<char>, Vec<char>)>,
) {
    let body = &clean[body_start..body_end];
    let decl_only = re(&format!(
        r"(?m)^[ \t]*(?:register[ \t]+)?(?:f32|float)[ \t]+({IDENT})[ \t]*;"
    ));
    for m in finditer(&decl_only, body, 0, body.len()) {
        if out.len() >= LIMIT {
            break;
        }
        let var: String = group(body, &m, 1).iter().collect();
        let (_, de) = span(&m, 0);
        let esc_var: String = escape(&cs(&var)).into_iter().collect();
        let assign_pat = re(&format!(
            r"(?m)^[ \t]*{esc_var}[ \t]*=[ \t]*({FLOAT_LIT})[ \t]*;"
        ));
        let assigns = finditer(&assign_pat, body, 0, body.len());
        if assigns.len() != 1 {
            continue;
        }
        let (as_, ae) = span(&assigns[0], 0);
        if as_ < de {
            continue;
        }
        let any_write = re(&format!(r"\b{esc_var}\s*(?:=(?!=)|[+\-*/]=)"));
        if finditer(&any_write, body, 0, body.len()).len() != 1 {
            continue;
        }
        let m_lit: String = group(body, &assigns[0], 1).iter().collect();

        // Find `var * K` or `K * var` after the assignment.
        let mul_vk = re(&format!(r"\b{esc_var}\b\s*\*\s*({FLOAT_LIT})"));
        let mul_kv = re(&format!(r"({FLOAT_LIT})\s*\*\s*\b{esc_var}\b"));
        let mut mul_hits: Vec<(usize, usize, String)> = Vec::new();
        for mm in finditer(&mul_vk, body, ae, body.len()) {
            let (s, e) = span(&mm, 0);
            let k_lit: String = group(body, &mm, 1).iter().collect();
            mul_hits.push((body_start + s, body_start + e, k_lit));
        }
        for mm in finditer(&mul_kv, body, ae, body.len()) {
            let (s, e) = span(&mm, 0);
            let k_lit: String = group(body, &mm, 1).iter().collect();
            mul_hits.push((body_start + s, body_start + e, k_lit));
        }
        if mul_hits.is_empty() {
            continue;
        }
        let k_lit = mul_hits[0].2.clone();
        if !mul_hits.iter().all(|(_, _, k)| k == &k_lit) {
            continue;
        }
        let all_uses = finditer(&re(&format!(r"\b{esc_var}\b")), body, ae, body.len());
        if all_uses.len() != mul_hits.len() {
            continue;
        }
        let Some((arg_s, arg_e)) =
            find_call_arg_literal(clean, body_start, body_start + as_, &k_lit)
        else {
            continue;
        };

        let (rem_s, rem_e) = line_span_with_newline(source, body_start + as_, body_start + ae);
        let mut edits: Vec<Edit> = vec![
            (arg_s, arg_e, cs(&format!("{var} = {k_lit}"))),
            (rem_s, rem_e, Vec::new()),
        ];
        for &(ms, me, _) in &mul_hits {
            edits.push((ms, me, cs(&format!("{var} * {m_lit}"))));
        }
        edits.sort_by_key(|(s, e, _)| (*s, *e));
        let cand = edit(source, &edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body_start = part.opening + 1;
    let body_end = part.end - 1;
    let mut out = Vec::new();
    let mut seen: HashSet<Vec<char>> = HashSet::new();

    try_comma_mul_rewrites(
        source,
        &part.clean,
        part.opening,
        body_start,
        body_end,
        &mut seen,
        &mut out,
    );
    try_float_local_rewrites(
        source,
        &part.clean,
        body_start,
        body_end,
        &mut seen,
        &mut out,
    );

    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_call_arg_float_const_assign.variants" => {
            let out = variants(&text(args[0]), &text(args[1]));
            Some(list(&out, |(family, source)| {
                tuple(&[s(family), s(source)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_comma_mul_with_preceding_call_arg() {
        let before = "\
void *f(u8 *p) {
    vcall(p, 1.0f);
    *(s16 *)(p + 0x76) = (s16)(1.0f * (0, 255.0f));
    *(s16 *)(p + 0x78) = (s16)(1.0f * (0, 255.0f));
    return p;
}
";
        let out = variants(&cs(before), &cs("f"));
        assert_eq!(out.len(), 1);
        let got: String = out[0].1.iter().collect();
        assert!(got.contains("    f32 __ido_fconst;\n"), "{got}");
        assert!(got.contains("vcall(p, __ido_fconst = 1.0f);"), "{got}");
        assert!(
            got.contains("*(s16 *)(p + 0x76) = (s16)(__ido_fconst * 255.0f);"),
            "{got}"
        );
        assert!(
            got.contains("*(s16 *)(p + 0x78) = (s16)(__ido_fconst * 255.0f);"),
            "{got}"
        );
    }

    #[test]
    fn rewrites_float_const_local_using_preceding_call_arg() {
        let before = "\
void *f(u8 *p) {
    f32 k_255p0;
    vcall(p, 1.0f);
    k_255p0 = 255.0f;
    *(s16 *)(p + 0x76) = (s16)(k_255p0 * 1.0f);
    return p;
}
";
        let out = variants(&cs(before), &cs("f"));
        assert_eq!(out.len(), 1);
        let got: String = out[0].1.iter().collect();
        assert!(got.contains("vcall(p, k_255p0 = 1.0f);"), "{got}");
        assert!(!got.contains("k_255p0 = 255.0f;"), "{got}");
        assert!(
            got.contains("*(s16 *)(p + 0x76) = (s16)(k_255p0 * 255.0f);"),
            "{got}"
        );
    }

    #[test]
    fn skips_when_no_matching_call_arg() {
        let before = "\
void *f(u8 *p) {
    vcall(p, 2.0f);
    *(s16 *)(p + 0x76) = (s16)(1.0f * (0, 255.0f));
    return p;
}
";
        assert!(variants(&cs(before), &cs("f")).is_empty());
    }
}
