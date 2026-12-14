//! A float global multiplied in a product, read as the first element of an array (`extern f32 k[];` and `x * k[0]`),
//! every such global at once, the global written as the right factor in one child and the left in the other.
//!
//! Why (measured on IDO 7.1 -O2, not traced in uopt): for a commutative float multiply of a field read through a
//! pointer (an indirect load) and a plain global (a direct load), IDO puts the indirect load first whatever the source
//! order: it is loaded first into the next temporary and becomes `mul.s`'s first operand. Swapping the factors alone
//! changes nothing, and so does the array view alone. Once the global is read as `k[0]` both factors are indirect
//! loads and the source order decides; `x * k[0]` gave the target's order (the constant loaded first, `mul.s $f18,
//! $f10, $f16` with the constant in `$f10`). Neither step improves alone, so a greedy chain of
//! `scalar_global_array_view` and `float_mul_operand_swap` cannot reach it: this family offers both at once.
//!
//! Case: a 58-instruction IDO 7.1 N64 function that builds a matrix and rotates it twice by a field scaled from
//! degrees to radians (`D * o->a[o->idx]`, two pool constants). `o->a[o->idx] * D[0]` with `extern f32 D[];` for both
//! constants: 20 -> 0.
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_mul_global_array_factor",
    families: &["float_mul_global_array_factor"],
    needs: &["source", "name"],
    order: 181,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_mul_global_array_factor";

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

pub(super) fn occurrences(text: &[char], name: &[char], from: usize, to: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let n = name.len();
    let mut i = from;
    while i + n <= to {
        if text[i..i + n] == *name
            && (i == 0 || !is_ident(text[i - 1]))
            && (i + n == text.len() || !is_ident(text[i + n]))
        {
            out.push(i);
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

pub(super) fn skip_ws_back(t: &[char], mut at: usize) -> usize {
    while at > 0 && t[at - 1].is_whitespace() {
        at -= 1;
    }
    at
}

pub(super) fn skip_ws(t: &[char], mut at: usize) -> usize {
    while at < t.len() && t[at].is_whitespace() {
        at += 1;
    }
    at
}

fn close(t: &[char], open: usize) -> Option<usize> {
    let (o, c) = (t[open], if t[open] == '(' { ')' } else { ']' });
    let mut depth = 0;
    for (k, &ch) in t.iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

/// True when `t[open..close_end]` is a pointer cast such as `(f32 *)` or `(const f32 *)`.
fn is_pointer_cast(t: &[char], open: usize, close_end: usize) -> bool {
    if open + 2 >= close_end || t[open] != '(' || t[close_end - 1] != ')' {
        return false;
    }
    let inner = &t[open + 1..close_end - 1];
    let mut has_ident = false;
    let mut has_star = false;
    for &c in inner {
        if is_ident(c) {
            has_ident = true;
        } else if c == '*' {
            has_star = true;
        } else if !c.is_whitespace() {
            return false;
        }
    }
    has_ident && has_star
}

/// The end of a multiplicative factor starting at `at`: a postfix expression, or a unary pointer dereference
/// (`*p`, `*(p + 1)`, `*(f32 *)(arg0 + 0x84)`), or None when there is none.
pub(super) fn postfix_end(t: &[char], at: usize) -> Option<usize> {
    let mut i = at;
    if i < t.len() && t[i] == '*' {
        i = skip_ws(t, i + 1);
        while i < t.len() && t[i] == '(' {
            let after_paren = close(t, i)?;
            if is_pointer_cast(t, i, after_paren) {
                i = skip_ws(t, after_paren);
                if i < t.len() && t[i] == '*' {
                    i = skip_ws(t, i + 1);
                }
            } else {
                break;
            }
        }
    }
    if i < t.len() && t[i] == '(' {
        i = close(t, i)?;
    } else {
        let s = i;
        while i < t.len() && is_ident(t[i]) {
            i += 1;
        }
        if i == s {
            return None;
        }
    }
    loop {
        let j = skip_ws(t, i);
        if j < t.len() && (t[j] == '[' || t[j] == '(') {
            i = close(t, j)?;
        } else if j + 1 < t.len() && t[j] == '-' && t[j + 1] == '>' || j < t.len() && t[j] == '.' {
            let mut k = skip_ws(t, j + if t[j] == '.' { 1 } else { 2 });
            let s = k;
            while k < t.len() && is_ident(t[k]) {
                k += 1;
            }
            if k == s {
                return Some(i);
            }
            i = k;
        } else {
            return Some(i);
        }
    }
}

fn open_paren(t: &[char], close_end: usize) -> Option<usize> {
    if close_end == 0 || t[close_end - 1] != ')' {
        return None;
    }
    let mut depth = 0;
    let mut k = close_end;
    while k > 0 {
        k -= 1;
        if t[k] == ')' {
            depth += 1;
        } else if t[k] == '(' {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// The start of a multiplicative factor ending at `end` (exclusive), scanning back over `]`, `)`, members, a name,
/// and an optional unary pointer dereference with pointer cast (`*p`, `*(f32 *)(arg0 + 0x84)`).
pub(super) fn postfix_start(t: &[char], end: usize) -> Option<usize> {
    let mut i = end;
    let base = loop {
        if i == 0 {
            return None;
        }
        let c = t[i - 1];
        if c == ']' || c == ')' {
            let (o, cl) = if c == ']' { ('[', ']') } else { ('(', ')') };
            let mut depth = 0;
            let mut k = i;
            loop {
                if k == 0 {
                    return None;
                }
                k -= 1;
                if t[k] == cl {
                    depth += 1;
                } else if t[k] == o {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            i = skip_ws_back(t, k);
            if c == ')' && (i == 0 || !is_ident(t[i - 1]) && t[i - 1] != ']' && t[i - 1] != ')') {
                break k;
            }
        } else if is_ident(c) {
            while i > 0 && is_ident(t[i - 1]) {
                i -= 1;
            }
            let s = i;
            let b = skip_ws_back(t, s);
            if b >= 2 && t[b - 1] == '>' && t[b - 2] == '-' {
                i = skip_ws_back(t, b - 2);
            } else if b >= 1 && t[b - 1] == '.' {
                i = skip_ws_back(t, b - 1);
            } else {
                break s;
            }
        } else {
            return None;
        }
    };
    let mut start = base;
    let b = skip_ws_back(t, start);
    if b > 0 && t[b - 1] == ')' {
        if let Some(op) = open_paren(t, b) {
            if is_pointer_cast(t, op, b) {
                let b2 = skip_ws_back(t, op);
                if b2 > 0 && t[b2 - 1] == '*' && !binary_star(t, b2 - 1) {
                    return Some(b2 - 1);
                }
            }
        }
    }
    if b > 0 && t[b - 1] == '*' && !binary_star(t, b - 1) {
        start = b - 1;
    }
    Some(start)
}

/// True when the `*` at `star` is a binary multiply (an operand ends right before it).
pub(super) fn binary_star(t: &[char], star: usize) -> bool {
    let b = skip_ws_back(t, star);
    b > 0 && (is_ident(t[b - 1]) || t[b - 1] == ']' || t[b - 1] == ')' || t[b - 1] == '.')
}

/// A postfix expression on the left of `*` is a complete factor only if
/// a preceding multiplication, division, remainder, cast or unary operator
/// does not bind to it first. Bare unary and binary signs are ambiguous here.
pub(super) fn complete_product(t: &[char], start: usize, end: usize) -> bool {
    let before = skip_ws_back(t, start);
    if before > 0 && matches!(t[before - 1], '*' | '/' | '%' | ')' | '&' | '~' | '!' | '+' | '-') {
        return false;
    }
    let mut word_start = before;
    while word_start > 0 && is_ident(t[word_start - 1]) {
        word_start -= 1;
    }
    const UNARY_WORDS: &[&str] = &["sizeof", "_Alignof", "alignof", "co_await", "new", "delete"];
    if UNARY_WORDS.iter().any(|word| word.chars().eq(t[word_start..before].iter().copied())) {
        return false;
    }
    let after = skip_ws(t, end);
    !matches!(t.get(after..after + 2), Some(['+', '+'] | ['-', '-']))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let masked = blank(source);
    let decl_rx = re_m(r"^extern\s+(f32|f64|float|double)\s+([A-Za-z_][A-Za-z0-9_]*)\s*;");
    // (decl start, decl end, type, symbol, products: (other start, other end, global at, global on the left))
    let mut globals = Vec::new();
    for m in finditer(&decl_rx, &masked, 0, fs) {
        let (ds, de) = (m[0].unwrap(), m[1].unwrap());
        let ty: String = group(source, &m, 1).iter().collect();
        let sym: Vec<char> = group(source, &m, 2).to_vec();
        let uses = occurrences(&masked, &sym, de, masked.len());
        let mut products = Vec::new();
        let mut ok = !uses.is_empty();
        for &u in &uses {
            let after = skip_ws(&masked, u + sym.len());
            let before = skip_ws_back(&masked, u);
            if after < masked.len() && matches!(masked[after], '[' | '(') || before > 0 && matches!(masked[before - 1], '.' | '&')
                || before > 1 && masked[before - 1] == '>' && masked[before - 2] == '-'
            {
                ok = false;
                break;
            }
            if u < fs || u >= fe {
                continue;
            }
            if after < masked.len() && masked[after] == '*' && masked.get(after + 1) != Some(&'=') {
                let os = skip_ws(&masked, after + 1);
                if let Some(oe) = postfix_end(&masked, os).filter(|&oe| complete_product(&masked, u, oe)) {
                    products.push((os, oe, u, true));
                }
            } else if before > 0 && masked[before - 1] == '*' && binary_star(&masked, before - 1) {
                let oe = skip_ws_back(&masked, before - 1);
                if let Some(os) = postfix_start(&masked, oe).filter(|&os| complete_product(&masked, os, u + sym.len())) {
                    products.push((os, oe, u, false));
                }
            }
        }
        if ok && !products.is_empty() {
            globals.push((ds, de, ty, sym, uses, products));
        }
    }
    if globals.is_empty() {
        return vec![];
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for right in [true, false] {
        // Edits as (start, end, replacement), applied back to front.
        let mut edits: Vec<(usize, usize, Vec<char>)> = Vec::new();
        for (ds, de, ty, sym, uses, products) in &globals {
            let symbol: String = sym.iter().collect();
            edits.push((*ds, *de, format!("extern {ty} {symbol}[];").chars().collect()));
            let mut in_product = std::collections::HashSet::new();
            for &(os, oe, u, left) in products {
                in_product.insert(u);
                let other: Vec<char> = source[os..oe].to_vec();
                let g: Vec<char> = format!("{symbol}[0]").chars().collect();
                let (s, e) = if left { (u, oe) } else { (os, u + sym.len()) };
                let mut rep = Vec::new();
                if right {
                    rep.extend(other);
                    rep.extend(" * ".chars());
                    rep.extend(g);
                } else {
                    rep.extend(g);
                    rep.extend(" * ".chars());
                    rep.extend(other);
                }
                edits.push((s, e, rep));
            }
            for &u in uses {
                if !in_product.contains(&u) {
                    edits.push((u, u + sym.len(), format!("{symbol}[0]").chars().collect()));
                }
            }
        }
        edits.sort_by_key(|e| e.0);
        if edits.windows(2).any(|w| w[0].1 > w[1].0) {
            continue;
        }
        let mut next = source.to_vec();
        for (s, e, rep) in edits.into_iter().rev() {
            next.splice(s..e, rep);
        }
        if next != source && !out.iter().any(|(_, t)| *t == next) {
            out.push((cs(FAMILY), next));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_mul_global_array_factor.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "typedef struct { f32 a[19]; f32 b[19]; s32 idx; } Obj;\nvoid g(void *, f32, s32);\n\
extern f32 D_80341EF8;\nextern f32 D_80341EFC;\nextern s32 gCount;\n\
void f(Obj *arg0, f32 *m) {\n    g(m, D_80341EF8 * arg0->a[arg0->idx], 0x7A);\n    g(m, arg0->b[arg0->idx] * D_80341EFC, 0x78);\n    gCount = 1;\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn every_float_factor_global_as_an_array_read_in_both_orders() {
        let out = texts(SRC);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("extern f32 D_80341EF8[];\nextern f32 D_80341EFC[];"), "{}", out[0]);
        assert!(out[0].contains("g(m, arg0->a[arg0->idx] * D_80341EF8[0], 0x7A);"), "{}", out[0]);
        assert!(out[0].contains("g(m, arg0->b[arg0->idx] * D_80341EFC[0], 0x78);"), "{}", out[0]);
        assert!(out[0].contains("extern s32 gCount;") && out[0].contains("gCount = 1;"));
        assert!(out[1].contains("g(m, D_80341EF8[0] * arg0->a[arg0->idx], 0x7A);"), "{}", out[1]);
        assert!(out[1].contains("g(m, D_80341EFC[0] * arg0->b[arg0->idx], 0x78);"), "{}", out[1]);
    }

    #[test]
    fn leaves_globals_outside_products_and_address_uses_alone() {
        let src = "extern f32 k;\nextern f32 j;\nvoid h(f32 *);\nvoid f(f32 *p) {\n    *p = k;\n    h(&j);\n    *p = j * 2.0f;\n}\n";
        assert!(texts(src).is_empty(), "{:?}", texts(src));
    }

    #[test]
    fn a_dereference_is_not_a_product() {
        let src = "extern f32 k;\nvoid f(f32 *p, f32 x) {\n    *p = x;\n    *p = (x) * k + 1.0f;\n}\n";
        let out = texts(src);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("*p = (x) * k[0] + 1.0f;"), "{}", out[0]);
        assert!(out[1].contains("*p = k[0] * (x) + 1.0f;"), "{}", out[1]);
    }

    #[test]
    fn raw_offset_pointer_dereference_factors_on_either_side() {
        let src = "extern f32 D_80343B80;\nextern f32 D_80343B84;\nextern f32 D_80343B88;\n\
void f(u8 *arg0, f32 sp30) {\n\
    if (sp30 < (D_80343B80 * *(f32 *)(arg0 + 0x84))) {\n\
        sp30 = (*(f32 *)(arg0 + 0x7C) * D_80343B84);\n\
        sp30 = (D_80343B88 * *(f32 *)arg0);\n\
    }\n\
}\n";
        let out = texts(src);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("extern f32 D_80343B80[];\nextern f32 D_80343B84[];\nextern f32 D_80343B88[];"), "{}", out[0]);
        assert!(out[0].contains("sp30 < (*(f32 *)(arg0 + 0x84) * D_80343B80[0])"), "{}", out[0]);
        assert!(out[0].contains("sp30 = (*(f32 *)(arg0 + 0x7C) * D_80343B84[0]);"), "{}", out[0]);
        assert!(out[0].contains("sp30 = (*(f32 *)arg0 * D_80343B88[0]);"), "{}", out[0]);
        assert!(out[1].contains("sp30 < (D_80343B80[0] * *(f32 *)(arg0 + 0x84))"), "{}", out[1]);
        assert!(out[1].contains("sp30 = (D_80343B84[0] * *(f32 *)(arg0 + 0x7C));"), "{}", out[1]);
        assert!(out[1].contains("sp30 = (D_80343B88[0] * *(f32 *)arg0);"), "{}", out[1]);
    }
}
