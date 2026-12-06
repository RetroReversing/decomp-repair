//! ppc_mwcc_repairs: targeted C rewrites for Metrowerks CodeWarrior PowerPC (GameCube / Wii / Gekko / Broadway).
//!
//! CodeWarrior PPC (`mwcceppc`) is sensitive to several C idioms that shift float/integer instruction selection,
//! `fmadds`/`fmsubs` contraction, `mtctr`/`bdnz` counted loops, `rlwinm` bitfield extraction, and `frsp` rounding:
//!
//! 1. `ppc_float_literal_suffix`: toggle single-precision `f` suffix on decimal float literals (`0.0` <-> `0.0f`),
//!    switching `lfd` + `frsp` vs `lfs` in `.sdata2`.
//! 2. `ppc_fma_split`: split `lhs = a * b + c;` / `lhs = a * b - c;` through a local temporary to control `fmadds`
//!    / `fmsubs` contraction vs separate `fmuls` + `fadds`/`fsubs`.
//! 3. `ppc_const_mul_div`: swap power-of-two float divisions and reciprocal multiplies (`/ 2.0f` <-> `* 0.5f`, etc.).
//! 4. `ppc_loop_iv_style`: swap post-increment (`i++`), pre-increment (`++i`), and `i += 1` in loop headers and steps.
//! 5. `ppc_temp_barrier_split`: break `return expr;` through a typed local variable to match register/scheduling order.
//! 6. `ppc_signed_unsigned_cast`: toggle signed/unsigned integer casts (`(s32)` <-> `(u32)`, `(s16)` <-> `(u16)`,
//!    `(s8)` <-> `(u8)`) for `extsh`/`extsb`/`clrlwi` diffs.
//! 7. `ppc_counted_loop_shape`: rewrite simple counted `for (i = 0; i < N; i++)` loops into countdown / `do-while`
//!    forms that steer MWCC's `mtctr`/`bdnz` loop lowering.
//! 8. `ppc_bitfield_mask_shift`: toggle `(x >> s) & m` <-> `(x & (m << s)) >> s` and `x & 0xFF` <-> `(u8)x` for
//!    `rlwinm` vs `srwi`+`andi.` instruction selection.
//! 9. `ppc_float_cast_precision`: toggle `(f32)` <-> `(f64)` and `(float)` <-> `(double)` casts (`frsp` emission).
//! 10. `ppc_mwcc_pragma_probe`: wrap the function with common MWCC per-function pragmas (`dont_inline`, `scheduling`,
//!     `fp_contract`).

use std::collections::HashSet;

use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ppc_mwcc_repairs",
    families: &[
        "ppc_float_literal_suffix",
        "ppc_fma_split",
        "ppc_const_mul_div",
        "ppc_loop_iv_style",
        "ppc_temp_barrier_split",
        "ppc_signed_unsigned_cast",
        "ppc_counted_loop_shape",
        "ppc_bitfield_mask_shift",
        "ppc_float_cast_precision",
        "ppc_mwcc_pragma_probe",
    ],
    needs: &["source", "name"],
    order: 1500,
    lanes: &["draft", "beam", "local"],
    archs: &["ppc"],
    directives: true,
    sdk: false,
};

const MAX_VARIANTS: usize = 48;

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident_str(s: &str) -> bool {
    let mut it = s.chars();
    it.next().is_some_and(is_ident_start) && it.all(is_ident)
}

fn push_variant(
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
    family: &str,
    prefix: &str,
    new_fn: String,
    suffix: &str,
    orig_fn: &str,
) {
    if out.len() >= MAX_VARIANTS || new_fn == orig_fn {
        return;
    }
    let full = format!("{prefix}{new_fn}{suffix}");
    if seen.insert(full.clone()) {
        out.push((cs(family), cs(&full)));
    }
}

/// 1. Toggle `f` suffix on decimal floating-point literals inside the function body.
fn float_literal_suffix(fn_text: &str) -> Vec<String> {
    let bytes = fn_text.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    let mut spans: Vec<(usize, usize, bool)> = vec![];
    while i < n {
        // Skip string literals and single-line comments.
        if bytes[i] == b'"' {
            i += 1;
            while i < n && bytes[i] != b'"' {
                if bytes[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i].is_ascii_digit() && (i == 0 || !is_ident(bytes[i - 1] as char)) {
            let start = i;
            if i + 1 < n && bytes[i] == b'0' && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
                i += 2;
                while i < n && bytes[i].is_ascii_hexdigit() {
                    i += 1;
                }
                continue;
            }
            while i < n && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i < n && bytes[i] == b'.' {
                i += 1;
                let frac_start = i;
                while i < n && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i > frac_start {
                    if i < n && (bytes[i] == b'e' || bytes[i] == b'E') {
                        let e_pos = i;
                        i += 1;
                        if i < n && (bytes[i] == b'+' || bytes[i] == b'-') {
                            i += 1;
                        }
                        let exp_start = i;
                        while i < n && bytes[i].is_ascii_digit() {
                            i += 1;
                        }
                        if i == exp_start {
                            i = e_pos;
                        }
                    }
                    let has_f = i < n && (bytes[i] == b'f' || bytes[i] == b'F');
                    let end = if has_f { i + 1 } else { i };
                    if end >= n || !is_ident(bytes[end] as char) {
                        spans.push((start, end, has_f));
                    }
                    i = end;
                    continue;
                }
            }
            continue;
        }
        i += 1;
    }

    let mut results = vec![];
    for &(s, e, has_f) in spans.iter().take(6) {
        let repl = if has_f {
            fn_text[s..e - 1].to_string()
        } else {
            format!("{}f", &fn_text[s..e])
        };
        results.push(format!("{}{}{}", &fn_text[..s], repl, &fn_text[e..]));
    }
    if spans.len() > 1 {
        // Also propose toggling all float literals together.
        for add_f in [true, false] {
            let mut cur = String::with_capacity(fn_text.len() + spans.len());
            let mut pos = 0;
            let mut changed = false;
            for &(s, e, has_f) in &spans {
                cur.push_str(&fn_text[pos..s]);
                if add_f && !has_f {
                    cur.push_str(&fn_text[s..e]);
                    cur.push('f');
                    changed = true;
                } else if !add_f && has_f {
                    cur.push_str(&fn_text[s..e - 1]);
                    changed = true;
                } else {
                    cur.push_str(&fn_text[s..e]);
                }
                pos = e;
            }
            cur.push_str(&fn_text[pos..]);
            if changed {
                results.push(cur);
            }
        }
    }
    results
}

/// 2. Split simple `lhs = a * b + c;` / `lhs = a * b - c;` through a local float temporary.
fn fma_split(fn_text: &str) -> Vec<String> {
    let mut results = vec![];
    let lines: Vec<&str> = fn_text.split('\n').collect();
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        let Some(stmt) = trimmed.strip_suffix(';') else { continue };
        let Some(eq) = stmt.find(" = ") else { continue };
        let lhs = stmt[..eq].trim();
        let rhs = stmt[eq + 3..].trim();
        if lhs.is_empty() || lhs.contains(' ') || rhs.contains('(') || rhs.contains('?') {
            continue;
        }
        let Some(mul) = rhs.find(" * ") else { continue };
        let a = rhs[..mul].trim();
        let rest = rhs[mul + 3..].trim();
        let (op, b, c) = if let Some(p) = rest.find(" + ") {
            ("+", rest[..p].trim(), rest[p + 3..].trim())
        } else if let Some(m) = rest.find(" - ") {
            ("-", rest[..m].trim(), rest[m + 3..].trim())
        } else {
            continue;
        };
        if a.is_empty() || b.is_empty() || c.is_empty() {
            continue;
        }
        let indent = &line[..line.len() - line.trim_start().len()];
        let mut next = lines.clone();
        let replacement = format!(
            "{indent}{{\n{indent}    f32 _ppc_fma_tmp = {a} * {b};\n{indent}    {lhs} = _ppc_fma_tmp {op} {c};\n{indent}}}"
        );
        next[idx] = &replacement;
        results.push(next.join("\n"));
        if results.len() >= 4 {
            break;
        }
    }
    results
}

/// 3. Swap power-of-two float divisions and reciprocal multiplies.
fn const_mul_div(fn_text: &str) -> Vec<String> {
    const PAIRS: &[(&str, &str)] = &[
        ("/ 2.0f", "* 0.5f"),
        ("/ 4.0f", "* 0.25f"),
        ("/ 8.0f", "* 0.125f"),
        ("/ 16.0f", "* 0.0625f"),
        ("/ 2.0", "* 0.5"),
        ("/ 4.0", "* 0.25"),
    ];
    let mut results = vec![];
    for &(div_pat, mul_pat) in PAIRS {
        if fn_text.contains(div_pat) {
            results.push(fn_text.replacen(div_pat, mul_pat, 1));
        }
        if fn_text.contains(mul_pat) {
            results.push(fn_text.replacen(mul_pat, div_pat, 1));
        }
    }
    results
}

/// 4. Toggle `i++` <-> `++i` and `i += 1` <-> `++i` on simple identifiers.
fn loop_iv_style(fn_text: &str) -> Vec<String> {
    let mut results = vec![];
    let bytes = fn_text.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    while i + 2 < n && results.len() < 6 {
        // `ident++`
        if is_ident_start(bytes[i] as char) && (i == 0 || !is_ident(bytes[i - 1] as char)) {
            let start = i;
            while i < n && is_ident(bytes[i] as char) {
                i += 1;
            }
            let ident = &fn_text[start..i];
            if i + 2 <= n && &fn_text[i..i + 2] == "++" && (i + 2 >= n || bytes[i + 2] != b'+') {
                results.push(format!("{}++{}{}", &fn_text[..start], ident, &fn_text[i + 2..]));
                i += 2;
                continue;
            }
            if i + 5 <= n && &fn_text[i..i + 5] == " += 1" && (i + 5 >= n || !bytes[i + 5].is_ascii_alphanumeric()) {
                results.push(format!("{}++{}{}", &fn_text[..start], ident, &fn_text[i + 5..]));
                i += 5;
                continue;
            }
            continue;
        }
        // `++ident`
        if &fn_text[i..i + 2] == "++" && is_ident_start(bytes[i + 2] as char) {
            let start = i;
            let mut j = i + 2;
            while j < n && is_ident(bytes[j] as char) {
                j += 1;
            }
            let ident = &fn_text[start + 2..j];
            results.push(format!("{}{}++{}", &fn_text[..start], ident, &fn_text[j..]));
            i = j;
            continue;
        }
        i += 1;
    }
    results
}

/// 5. Split `return <expr>;` through a local variable matching the function's return type.
fn temp_barrier_split(fn_text: &str) -> Vec<String> {
    let Some(open_paren) = fn_text.find('(') else { return vec![] };
    let ret_sig = fn_text[..open_paren].trim();
    // Extract return type (everything before the function name token).
    let tokens: Vec<&str> = ret_sig.split_whitespace().collect();
    if tokens.len() < 2 {
        return vec![];
    }
    let ret_type = tokens[..tokens.len() - 1]
        .iter()
        .copied()
        .filter(|t| !matches!(*t, "static" | "inline" | "__inline" | "extern"))
        .collect::<Vec<_>>()
        .join(" ");
    if ret_type.is_empty() || ret_type == "void" {
        return vec![];
    }
    let mut results = vec![];
    let lines: Vec<&str> = fn_text.split('\n').collect();
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("return ") else { continue };
        let Some(expr) = rest.strip_suffix(';') else { continue };
        let expr = expr.trim();
        if expr.is_empty() || is_ident_str(expr) || expr.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let indent = &line[..line.len() - line.trim_start().len()];
        let mut next = lines.clone();
        let repl = format!(
            "{indent}{{\n{indent}    {ret_type} _ppc_ret = {expr};\n{indent}    return _ppc_ret;\n{indent}}}"
        );
        next[idx] = &repl;
        results.push(next.join("\n"));
        if results.len() >= 3 {
            break;
        }
    }
    results
}

/// 6. Toggle signed/unsigned integer casts (`(s32)` <-> `(u32)`, etc.).
fn signed_unsigned_cast(fn_text: &str) -> Vec<String> {
    const PAIRS: &[(&str, &str)] = &[
        ("(s32)", "(u32)"),
        ("(s16)", "(u16)"),
        ("(s8)", "(u8)"),
        ("(int)", "(unsigned int)"),
        ("(short)", "(unsigned short)"),
    ];
    let mut results = vec![];
    for &(a, b) in PAIRS {
        if fn_text.contains(a) {
            results.push(fn_text.replacen(a, b, 1));
        }
        if fn_text.contains(b) {
            results.push(fn_text.replacen(b, a, 1));
        }
    }
    results
}

/// 7. Rewrite simple `for (i = 0; i < N; i++)` headers into countdown forms (`mtctr`/`bdnz` shape).
fn counted_loop_shape(fn_text: &str) -> Vec<String> {
    let mut results = vec![];
    let lines: Vec<&str> = fn_text.split('\n').collect();
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("for (") else { continue };
        let Some(close) = rest.find(')') else { continue };
        let header = &rest[..close];
        let parts: Vec<&str> = header.split(';').map(str::trim).collect();
        if parts.len() != 3 {
            continue;
        }
        let Some(iv) = parts[0].strip_suffix(" = 0").map(str::trim) else { continue };
        if !is_ident_str(iv) {
            continue;
        }
        let cond_prefix = format!("{iv} < ");
        let Some(bound) = parts[1].strip_prefix(&cond_prefix).map(str::trim) else { continue };
        if bound.is_empty() {
            continue;
        }
        let step_ok = parts[2] == format!("{iv}++") || parts[2] == format!("++{iv}");
        if !step_ok {
            continue;
        }
        let indent = &line[..line.len() - line.trim_start().len()];
        let tail = &rest[close + 1..];
        for new_hdr in [
            format!("for ({iv} = {bound}; {iv} > 0; {iv}--)"),
            format!("for ({iv} = 0; {iv} < {bound}; ++{iv})"),
        ] {
            let new_line = format!("{indent}{new_hdr}{tail}");
            if new_line != *line {
                let mut next = lines.clone();
                next[idx] = &new_line;
                results.push(next.join("\n"));
            }
        }
        if results.len() >= 4 {
            break;
        }
    }
    results
}

/// 8. Toggle bitfield extraction forms (`x & 0xFF` <-> `(u8)x`, `x & 0xFFFF` <-> `(u16)x`,
///    and `(x >> s) & m` <-> `(x & (m << s)) >> s`).
fn bitfield_mask_shift(fn_text: &str) -> Vec<String> {
    let mut results = vec![];
    // `(ident & 0xFF)` <-> `(u8)ident`, `(ident & 0xFFFF)` <-> `(u16)ident`
    for &(mask, cast) in &[(" & 0xFF", "(u8)"), (" & 0xFFFF", "(u16)"), (" & 0xff", "(u8)"), (" & 0xffff", "(u16)")] {
        let mut from = 0;
        while let Some(rel) = fn_text[from..].find(mask) {
            let pos = from + rel;
            let before = &fn_text[..pos];
            let end = pos + mask.len();
            let ident_start = before
                .rfind(|c: char| !is_ident(c))
                .map(|p| p + 1)
                .unwrap_or(0);
            let ident = &before[ident_start..];
            if is_ident_str(ident) {
                results.push(format!("{}{cast}{ident}{}", &fn_text[..ident_start], &fn_text[end..]));
                break;
            }
            from = end;
        }
    }
    // `(x >> s) & m` -> `((x & (m << s)) >> s)`
    if let Some(sh) = fn_text.find(" >> ") {
        let before = &fn_text[..sh];
        if let Some(lp) = before.rfind('(') {
            let x = before[lp + 1..].trim();
            let after_sh = &fn_text[sh + 4..];
            if let Some(rp) = after_sh.find(") & ") {
                let s = after_sh[..rp].trim();
                let m_rest = &after_sh[rp + 4..];
                let m_end = m_rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(m_rest.len());
                let m = m_rest[..m_end].trim();
                if is_ident_str(x) && !s.is_empty() && !m.is_empty() {
                    let full_end = sh + 4 + rp + 4 + m_end;
                    results.push(format!(
                        "{}(({x} & ({m} << {s})) >> {s}){}",
                        &fn_text[..lp],
                        &fn_text[full_end..]
                    ));
                }
            }
        }
    }
    results
}

/// 9. Toggle `(f32)` <-> `(f64)` and `(float)` <-> `(double)` precision casts (`frsp` emission).
fn float_cast_precision(fn_text: &str) -> Vec<String> {
    const PAIRS: &[(&str, &str)] = &[("(f32)", "(f64)"), ("(float)", "(double)")];
    let mut results = vec![];
    for &(a, b) in PAIRS {
        if fn_text.contains(a) {
            results.push(fn_text.replacen(a, b, 1));
        }
        if fn_text.contains(b) {
            results.push(fn_text.replacen(b, a, 1));
        }
    }
    results
}

/// 10. Wrap the function with common MWCC per-function codegen pragmas.
fn mwcc_pragma_probe(fn_text: &str) -> Vec<String> {
    const PRAGMAS: &[(&str, &str)] = &[
        ("#pragma dont_inline on", "#pragma dont_inline reset"),
        ("#pragma scheduling off", "#pragma scheduling reset"),
        ("#pragma fp_contract off", "#pragma fp_contract reset"),
    ];
    let mut results = vec![];
    for &(open_p, close_p) in PRAGMAS {
        if !fn_text.contains(open_p) {
            results.push(format!("{open_p}\n{fn_text}\n{close_p}"));
        }
    }
    results
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let prefix: String = source[..start].iter().collect();
    let fn_text: String = source[start..end].iter().collect();
    let suffix: String = source[end..].iter().collect();

    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut seen: HashSet<String> = HashSet::new();

    let generators: &[(&str, fn(&str) -> Vec<String>)] = &[
        ("ppc_float_literal_suffix", float_literal_suffix),
        ("ppc_fma_split", fma_split),
        ("ppc_const_mul_div", const_mul_div),
        ("ppc_loop_iv_style", loop_iv_style),
        ("ppc_temp_barrier_split", temp_barrier_split),
        ("ppc_signed_unsigned_cast", signed_unsigned_cast),
        ("ppc_counted_loop_shape", counted_loop_shape),
        ("ppc_bitfield_mask_shift", bitfield_mask_shift),
        ("ppc_float_cast_precision", float_cast_precision),
        ("ppc_mwcc_pragma_probe", mwcc_pragma_probe),
    ];

    for &(family, gen) in generators {
        for cand in gen(&fn_text) {
            push_variant(&mut out, &mut seen, family, &prefix, cand, &suffix, &fn_text);
            if out.len() >= MAX_VARIANTS {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ppc_mwcc_repairs.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fam_texts(src: &str, name: &str, family: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .filter(|(f, _)| f.iter().collect::<String>() == family)
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn float_literal_and_const_mul_div() {
        let src = "f32 scale(f32 x) {\n    return (x + 1.0) / 2.0f;\n}\n";
        let fl = fam_texts(src, "scale", "ppc_float_literal_suffix");
        assert!(fl.iter().any(|t| t.contains("1.0f")), "{fl:?}");
        assert!(fl.iter().any(|t| t.contains("2.0;")), "{fl:?}");
        let md = fam_texts(src, "scale", "ppc_const_mul_div");
        assert!(md.iter().any(|t| t.contains("* 0.5f")), "{md:?}");
    }

    #[test]
    fn fma_split_and_temp_barrier() {
        let src = "f32 mac(f32 a, f32 b, f32 c) {\n    f32 r;\n    r = a * b + c;\n    return r + 1.0f;\n}\n";
        let fma = fam_texts(src, "mac", "ppc_fma_split");
        assert!(fma.iter().any(|t| t.contains("_ppc_fma_tmp = a * b;")), "{fma:?}");
        let tb = fam_texts(src, "mac", "ppc_temp_barrier_split");
        assert!(tb.iter().any(|t| t.contains("f32 _ppc_ret = r + 1.0f;")), "{tb:?}");
    }

    #[test]
    fn loop_iv_and_counted_loop_shape() {
        let src = "s32 sum(s32 *a, s32 n) {\n    s32 i, s = 0;\n    for (i = 0; i < n; i++) {\n        s += a[i];\n    }\n    return s;\n}\n";
        let iv = fam_texts(src, "sum", "ppc_loop_iv_style");
        assert!(iv.iter().any(|t| t.contains("++i")), "{iv:?}");
        let cl = fam_texts(src, "sum", "ppc_counted_loop_shape");
        assert!(cl.iter().any(|t| t.contains("for (i = n; i > 0; i--)")), "{cl:?}");
    }

    #[test]
    fn casts_and_bitfield_and_pragmas() {
        let src = "u32 unpack(u32 x, f32 y) {\n    u32 a = (x >> 8) & 0xFF;\n    s32 b = (s32)(f32)y;\n    return (u32)(a + (b & 0xFF));\n}\n";
        let su = fam_texts(src, "unpack", "ppc_signed_unsigned_cast");
        assert!(su.iter().any(|t| t.contains("(u32)(f32)y")), "{su:?}");
        let bf = fam_texts(src, "unpack", "ppc_bitfield_mask_shift");
        assert!(bf.iter().any(|t| t.contains("((x & (0xFF << 8)) >> 8)")), "{bf:?}");
        assert!(bf.iter().any(|t| t.contains("(u8)b")), "{bf:?}");
        let fc = fam_texts(src, "unpack", "ppc_float_cast_precision");
        assert!(fc.iter().any(|t| t.contains("(f64)y")), "{fc:?}");
        let pr = fam_texts(src, "unpack", "ppc_mwcc_pragma_probe");
        assert!(pr.iter().any(|t| t.contains("#pragma dont_inline on")), "{pr:?}");
        assert!(pr.iter().any(|t| t.contains("#pragma fp_contract off")), "{pr:?}");
    }

    #[test]
    fn missing_function_returns_empty() {
        assert!(variants(&cs("int foo(void) { return 0; }\n"), &cs("bar")).is_empty());
    }
}
