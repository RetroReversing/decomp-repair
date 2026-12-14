//! Rust-only repair: two products by one shared factor (`X = -(G * X); ... Y = C - G * d;` after `d = a - b;`), written
//! with the factor in a local loaded first and the subtraction and the first product staged inside one
//! `do { } while (0)` fence, the second product kept in the subtrahend's own variable:
//!
//! ```c
//! k = G;
//! do { a -= b; d = X * k; } while (0);
//! a *= k;
//! ...                       /* the statements between the two products, unchanged */
//! X = -d;
//! Y = C - a;
//! ```
//!
//! Measured on a 35-instruction N64 double-precision update (`sn-n64-281 -G0 -mips3 -O2 -mgas -meb -mcpu=VR4300
//! -mhard-float -mfp32`): the saved best (m2c's `d = a - b;` then a fence holding `X = -(G * X)` and `Y = C - G * d`)
//! scored 85, every library family left it there, and this child is exact. Each part alone is worse or no better:
//! - the factor as a local (`k = G;`) loads it once, before the subtraction, as the target does; written twice as the
//!   global, cse still shares it but the first scheduler is free to hoist the subtraction above the load (85, 105);
//! - the field read first (`X * k`) gives `mul.d $f0, $f0, $f2`, the target's operand order (`G * X`: 85, 305 with the
//!   field read too early);
//! - `a -= b; a *= k;` keeps the second product in the global pseudo of `a` (its own register, `$f4`), where a fresh
//!   `d` is a block-local quantity local-alloc ties to the factor's register (20, 80);
//! - the insn after a loop note depends on everything before it and is a barrier for everything after (sched.c's
//!   `loop_notes`, hypothesis read from the dump's LOG_LINKS: the next insn "sets all registers"). Ending the fence
//!   after the first product makes the second product follow it, the target's order (10 with the fence on the
//!   subtraction only: the two `mul.d` swap).
//!
//! The rewrite is faithful when `a` and `d` are float locals read nowhere after the second product, and the statements
//! between the products neither name `X`, `a`, `b`, `d` nor call anything (so moving the store of `X` past them
//! changes nothing a reader sees). One child.

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "fenced_scale_pair_stage",
    families: &["fenced_scale_pair_stage"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "fenced_scale_pair_stage";
const FLOAT: &str = r"(?:f32|f64|float|double)";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn named(m: &[Option<usize>], names: &std::collections::HashMap<String, usize>, k: &str) -> Option<(usize, usize)> {
    let n = names[k];
    match (m[2 * n], m[2 * n + 1]) {
        (Some(a), Some(b)) => Some((a, b)),
        _ => None,
    }
}

/// An lvalue: a name with members and subscripts, or one parenthesised group (three levels deep at most), such as
/// m2c's `(*(f64 *)(base + 0x28))`.
fn lvalue() -> String {
    format!(r"(?:{IDENT}(?:\s*(?:\.|->)\s*{IDENT}|\s*\[[^\[\]]*\])*|\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\))")
}

/// The shared factor: a name, optionally subscripted (`D_80073440[0]`), or a plain dereference of a name.
fn factor() -> String {
    format!(r"(?:\*\s*{IDENT}|{IDENT}(?:\s*\[[^\[\]]*\])*)")
}

fn word(t: &[char], name: &str) -> bool {
    re(&format!(r"\b{}\b", regex_escape(name))).search(t, 0).is_some()
}

fn regex_escape(t: &str) -> String {
    let mut out = String::new();
    for c in t.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else if c.is_whitespace() {
            out.push_str(r"\s*");
        } else {
            out.push('\\');
            out.push(c);
        }
    }
    out
}

/// The text with all whitespace removed, to compare two spellings of one expression.
fn squeeze(t: &[char]) -> String {
    t.iter().filter(|c| !c.is_whitespace()).collect()
}

/// `(f64) e`, `(e)` and `((f64) (e))` read as `e`.
fn unwrap(t: &[char]) -> Text {
    let mut t: Text = s(t).trim().chars().collect();
    loop {
        let cast = re(&format!(r"\A\(\s*{FLOAT}\s*\)\s*"));
        if let Some(m) = cast.match_at(&t, 0) {
            t = t[m[1].unwrap()..].to_vec();
            continue;
        }
        if t.first() == Some(&'(') && t.last() == Some(&')') && super::pattern_repairs::whole_group(&t) {
            t = s(&t[1..t.len() - 1]).trim().chars().collect();
            continue;
        }
        return t;
    }
}

/// `G * v` or `v * G` with `v` spelled `want`: the factor's text.
fn product_with(t: &[char], want: &str) -> Option<String> {
    let want = squeeze(&unwrap(&cs(want)));
    let t = unwrap(t);
    let star = top_level_star(&t)?;
    let (l, r) = (unwrap(&t[..star]), unwrap(&t[star + 1..]));
    let f = re(&format!(r"\A{}\Z", factor()));
    if squeeze(&r) == want && f.match_at(&l, 0).is_some() {
        return Some(squeeze(&l));
    }
    if squeeze(&l) == want && f.match_at(&r, 0).is_some() {
        return Some(squeeze(&r));
    }
    None
}

/// The one `*` at parenthesis depth 0 that is a binary operator, when there is exactly one.
fn top_level_star(t: &[char]) -> Option<usize> {
    let mut depth = 0i64;
    let mut found = None;
    for (i, &c) in t.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '*' if depth == 0 => {
                let before = t[..i].iter().rev().find(|c| !c.is_whitespace());
                if before.is_some_and(|&b| b.is_alphanumeric() || b == '_' || b == ')' || b == ']') {
                    if found.is_some() {
                        return None;
                    }
                    found = Some(i);
                }
            }
            '+' | '-' | '/' | '&' | '|' | '<' | '>' | '?' | '=' if depth == 0 => return None,
            _ => {}
        }
    }
    found
}

/// The declared type of a local `name` in `body` when it is a float type.
fn float_local(body: &[char], name: &str) -> Option<(usize, usize, String)> {
    let d = re_m(&format!(r"^[ \t]*({FLOAT})\s+{}\s*;[^\n]*\n?", regex_escape(name)));
    let m = d.search(body, 0)?;
    Some((m[0].unwrap(), m[1].unwrap(), s(group(body, &m, 1))))
}

fn fresh(body: &[char]) -> String {
    for name in ["scale", "factor", "scale_k", "scale_f"] {
        if !word(body, name) {
            return name.to_string();
        }
    }
    "scale_pair_k".to_string()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let base = part.opening + 1;
    let body = part.body().to_vec();
    let lv = lvalue();
    let head = re(&format!(
        concat!(
            r"(?P<d>{id})\s*=\s*(?P<a>{id})\s*-\s*(?P<b>{id})\s*;\s*",
            r"(?P<open>do\s*\{{\s*)?",
            r"(?P<x>{lv})\s*=\s*(?P<first>(?:\(\s*{fl}\s*\)\s*)?-\s*\((?:[^()]|\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\))*\))\s*;",
        ),
        id = IDENT,
        lv = lv,
        fl = FLOAT
    ));
    let mut at = 0;
    while let Some(m) = head.search(&body, at) {
        at = m[0].unwrap() + 1;
        if let Some(child) = rewrite(source, &body, base, &m, &head.names) {
            return vec![(cs(FAMILY), child)];
        }
    }
    vec![]
}

/// The statements after the head, up to the first brace: `(start, end)` of each, `end` after its `;`.
fn statements(body: &[char], mut at: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    loop {
        while at < body.len() && body[at].is_whitespace() {
            at += 1;
        }
        let start = at;
        let mut depth = 0i64;
        while at < body.len() {
            match body[at] {
                '(' => depth += 1,
                ')' => depth -= 1,
                '{' | '}' => return out,
                ';' if depth == 0 => break,
                _ => {}
            }
            at += 1;
        }
        if at >= body.len() {
            return out;
        }
        at += 1;
        out.push((start, at));
    }
}

fn rewrite(
    source: &[char],
    body: &[char],
    base: usize,
    m: &[Option<usize>],
    names: &std::collections::HashMap<String, usize>,
) -> Option<Text> {
    let g = |k: &str| named(m, names, k).map(|(a, b)| body[a..b].to_vec());
    let (d, a, b) = (s(&g("d")?), s(&g("a")?), s(&g("b")?));
    if d == a || d == b || a == b {
        return None;
    }
    let x = g("x")?;
    let xs = squeeze(&x);
    let open = named(m, names, "open").is_some();
    // The first product: `-(G * X)` (or `-(X * G)`), negated as a whole.
    let first = unwrap(&g("first")?);
    if first.first() != Some(&'-') {
        return None;
    }
    let factor_text = product_with(&first[1..], &xs)?;
    // The second: `Y = C - G * d` (or `C - d * G`), the first statement after the head that assigns from `d`.
    let assign = re(&format!(r"\A\s*(?P<y>{})\s*=\s*(?P<e>[^=][\s\S]*);\s*\Z", lvalue()));
    let list = statements(body, m[1].unwrap());
    let mut found = None;
    for (index, &(st, en)) in list.iter().enumerate() {
        if word(&body[st..en], &d) {
            found = Some(index);
            break;
        }
    }
    let index = found?;
    let (sst, send) = list[index];
    let sm = assign.match_at(&body[sst..send], 0)?;
    let y = group(&body[sst..send], &sm, 1).to_vec();
    let second = unwrap(group(&body[sst..send], &sm, 2));
    let minus = top_level_minus(&second)?;
    let c = unwrap(&second[..minus]);
    if re(&format!(r"\A{IDENT}(?:\s*\[[^\[\]]*\])*\Z")).match_at(&c, 0).is_none() {
        return None;
    }
    if product_with(&second[minus + 1..], &d)? != factor_text {
        return None;
    }
    let mid_start = m[1].unwrap();
    let mid: Text = body[mid_start..sst].to_vec();
    // The fence m2c's search left around the products closes right after the second one, or there is none.
    let close = re(r"\A\s*\}\s*while\s*\(\s*0\s*\)\s*;");
    let end = if open {
        let cm = close.match_at(&body[send..], 0)?;
        send + cm[1].unwrap()
    } else {
        send
    };
    // Faithfulness: the locals are floats; nothing between the products reads them, the stored field or calls out;
    // neither `a` nor `d` is read after the second product.
    float_local(body, &a)?;
    let (dstart, dend, kind) = float_local(body, &d)?;
    if squeeze(&mid).contains(&xs) || [&a, &b, &d].iter().any(|n| word(&mid, n)) {
        return None;
    }
    if re(&format!(r"{IDENT}\s*\(")).search(&mid, 0).is_some() || s(&mid).contains("++") || s(&mid).contains("--") {
        return None;
    }
    if squeeze(&y) == xs || [&a, &d].iter().any(|n| word(&y, n)) || word(&c, &a) || word(&c, &d) {
        return None;
    }
    let after = &body[end..];
    if word(after, &a) || word(after, &d) {
        return None;
    }
    let k = fresh(body);
    let indent = line_indent(body, m[0].unwrap());
    let mid_lines: Vec<String> = statements(&mid, 0)
        .into_iter()
        .map(|(st, en)| format!("{indent}{}\n", s(&mid[st..en]).split_whitespace().collect::<Vec<_>>().join(" ")))
        .collect();
    let (xt, yt, ct) = (s(&x).trim().to_string(), s(&y).trim().to_string(), s(&c));
    let text = format!(
        "{k} = {factor_text};\n{indent}do {{ {a} -= {b}; {d} = {xt} * {k}; }} while (0);\n{indent}{a} *= {k};\n{mids}{indent}{xt} = -{d};\n{indent}{yt} = {ct} - {a};",
        mids = mid_lines.concat()
    );
    let (start, _) = named(m, names, "d")?;
    let decl_indent = line_indent(body, dstart + 1);
    let declaration = format!("{}\n{decl_indent}{kind} {k};\n", s(&body[dstart..dend]).trim_end_matches('\n'));
    Some(edit(source, &[(base + dstart, base + dend, cs(&declaration)), (base + start, base + end, cs(&text))]))
}

fn top_level_minus(t: &[char]) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '-' if depth == 0 && i > 0 => {
                let before = t[..i].iter().rev().find(|c| !c.is_whitespace());
                if before.is_some_and(|&b| b.is_alphanumeric() || b == '_' || b == ')' || b == ']') {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn line_indent(body: &[char], at: usize) -> String {
    let start = body[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    body[start..].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "fenced_scale_pair_stage.variants" {
        return None;
    }
    let found = variants(&text(args[0]), &text(args[1]));
    Some(list(&found, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: &str = "extern f64 D_80073428;
extern f64 D_80073430;
extern f64 D_80073438;
extern f64 D_80073440[];
extern f64 D_80073448;
extern s32 D_8007B210;
extern s32 D_8007C400;
extern u8 D_8007C458[];

void func_80010348(void) {
    u8 *base_D_8007C458 = D_8007C458;
    f64 temp_ft0;
    f64 delta;
    f64 updated20;
    f64 threshold;

    updated20 = (*(f64 *)(base_D_8007C458 + 0x20));
    updated20 += D_80073428;
    temp_ft0 = (*(f64 *)(base_D_8007C458 + 0x10));
    temp_ft0 += D_80073430;
    threshold = D_80073438;
    (*(f64 *)(base_D_8007C458 + 0x20)) = updated20;
    do { } while (0);
    do { if (threshold <= temp_ft0) {
    delta = temp_ft0 - threshold;
do {
        (*(f64 *)(base_D_8007C458 + 0x28)) = (f64) -(D_80073440[0] * (*(f64 *)(base_D_8007C458 + 0x28)));
        D_8007C400 = D_8007B210;
        (*(f64 *)(base_D_8007C458 + 0x10)) = (f64) (D_80073448 - (D_80073440[0] * delta));
} while (0);
} } while (0);
}
";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("func_80010348")).into_iter().map(|(_, c)| s(&c)).collect()
    }

    fn flat(t: &str) -> String {
        t.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn stages_the_measured_exact_child() {
        let found = children(SAVED);
        assert_eq!(found.len(), 1, "{found:?}");
        let child = flat(&found[0]);
        assert!(child.contains("f64 delta; f64 scale;"), "{}", found[0]);
        assert!(
            child.contains(
                "do { if (threshold <= temp_ft0) { scale = D_80073440[0]; \
                 do { temp_ft0 -= threshold; delta = (*(f64 *)(base_D_8007C458 + 0x28)) * scale; } while (0); \
                 temp_ft0 *= scale; D_8007C400 = D_8007B210; \
                 (*(f64 *)(base_D_8007C458 + 0x28)) = -delta; \
                 (*(f64 *)(base_D_8007C458 + 0x10)) = D_80073448 - temp_ft0; } } while (0); }"
            ),
            "{}",
            found[0]
        );
        assert!(!child.contains("delta = temp_ft0 - threshold"));
    }

    #[test]
    fn reads_the_commuted_and_unfenced_spellings() {
        let plain = SAVED
            .replace("do {\n        (*(f64", "        (*(f64")
            .replace("delta));\n} while (0);", "delta));")
            .replace("(D_80073440[0] * delta)", "(delta * D_80073440[0])")
            .replace(
                "-(D_80073440[0] * (*(f64 *)(base_D_8007C458 + 0x28)))",
                "-((*(f64 *)(base_D_8007C458 + 0x28)) * D_80073440[0])",
            );
        let found = children(&plain);
        assert_eq!(found.len(), 1, "{plain}");
        assert!(flat(&found[0]).contains("temp_ft0 *= scale; D_8007C400 = D_8007B210;"), "{}", found[0]);
    }

    #[test]
    fn declines_unfaithful_shapes() {
        for source in [
            // Another factor in the second product.
            SAVED.replace("(D_80073440[0] * delta)", "(D_80073440[1] * delta)"),
            // The field read between the products.
            SAVED.replace("D_8007C400 = D_8007B210;", "D_8007C400 = (s32) (*(f64 *)(base_D_8007C458 + 0x28));"),
            // A call between the products.
            SAVED.replace("D_8007C400 = D_8007B210;", "D_8007C400 = func_80001234();"),
            // The subtrahend read later.
            SAVED.replace("} } while (0);\n}", "} } while (0);\n    D_8007C400 = (s32) temp_ft0;\n}"),
            // Not a float local.
            SAVED.replace("    f64 delta;\n", "    s32 delta;\n"),
            // Not a negated product.
            SAVED.replace("(f64) -(D_80073440[0]", "(f64) (D_80073440[0]"),
        ] {
            assert!(children(&source).is_empty(), "{source}");
        }
    }

    #[test]
    fn the_rewrite_computes_the_same_values() {
        for (a0, b0, x0, g0, c0) in [(3.5f64, 1.25, -2.0, 0.75, 9.0), (10.0, 10.0, 1.0e3, -0.5, 0.0), (0.1, 0.3, 7.0, 3.0, -1.0)] {
            let (x1, y1) = { let d = a0 - b0; (-(g0 * x0), c0 - g0 * d) };
            let (x2, y2) = { let k = g0; let mut a = a0; a -= b0; let d = x0 * k; a *= k; (-d, c0 - a) };
            assert_eq!((x1, y1), (x2, y2));
        }
    }
}
