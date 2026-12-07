//! A pointer local set to a global array's address inside a loop, written `(T *)((u8 *)SYM + zero)` with a zero
//! index assigned just before the loop, and its stores wrapped in `do { } while (0);`.
//!
//! The target holds `la $sN, SYM` in a saved register, hoisted into the loop's preheader after the loop's other
//! invariants, and stores through it (`sb $v0, 1($sN)`). Every plain spelling folds the address back into each store
//! (`lui $at; sb %lo(SYM+1)($at)`), SN64 GCC 2.7.2 -O1, a 336-instruction draw-queue walker:
//! - `T *p = (T *)SYM;` beside its stores: cse folds `(plus p 1)` into `(const (plus SYM 1))`, and the one
//!   `(mem p)` left is folded by loop.c's single-use replacement;
//! - the pointer set before the loop or at the loop's top: moved first (before the other invariants), and as a
//!   REG_EQUIV constant its live length is doubled (local-alloc.c), so global.c never gives it a register and reload
//!   substitutes the symbol again.
//! A sum with an index cse cannot see (`zero` is set in another block) is not a constant there, so the expander puts
//! `SYM` in a register of its own (not a user variable, so loop.c moves it where it stands, after the invariants
//! above it); combine folds the zero away after the loop. The `do { } while (0);` around the stores adds loop depth to
//! the pointer's references so it outranks the hoisted constants (2000 -> 0 together; each alone scores worse).

use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "symbol_pointer_zero_offset",
    families: &["symbol_pointer_zero_offset"],
    needs: &["source", "name"],
    order: 160,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Byte positions of `word` as a whole identifier in `t[from..to]`.
fn word_hits(t: &[char], word: &[char], from: usize, to: usize) -> Vec<usize> {
    let mut out = Vec::new();
    if word.is_empty() || to < word.len() {
        return out;
    }
    let mut i = from;
    while i + word.len() <= to {
        if &t[i..i + word.len()] == word
            && (i == 0 || !is_ident(t[i - 1]))
            && (i + word.len() >= t.len() || !is_ident(t[i + word.len()]))
        {
            out.push(i);
            i += word.len();
        } else {
            i += 1;
        }
    }
    out
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn ident_at(t: &[char], i: usize) -> Option<(usize, usize)> {
    if i < t.len() && (t[i].is_ascii_alphabetic() || t[i] == '_') && (i == 0 || !is_ident(t[i - 1])) {
        let mut j = i;
        while j < t.len() && is_ident(t[j]) {
            j += 1;
        }
        return Some((i, j));
    }
    None
}

/// `extern ... SYM[...]` declared at file scope: the symbol is an array, so `(u8 *)SYM` is its address.
fn array_extern(t: &[char], sym: &[char]) -> bool {
    let text: String = t.iter().collect();
    let s: String = sym.iter().collect();
    text.lines().any(|line| {
        let l = line.trim_start();
        if !l.starts_with("extern") {
            return false;
        }
        let lc: Vec<char> = l.chars().collect();
        word_hits(&lc, &cs(&s), 0, lc.len()).into_iter().any(|p| {
            let q = skip_ws(&lc, p + s.chars().count());
            q < lc.len() && lc[q] == '['
        })
    })
}

/// A declaration `T *P = (T *)SYM;` (or `= SYM;`) in `t[from..to]`: (start of the initializer, its end at `;`,
/// pointer name, cast type text, symbol).
struct Init {
    init_start: usize,
    init_end: usize,
    pointer: Vec<char>,
    cast: Option<Vec<char>>,
    symbol: Vec<char>,
}

fn pointer_inits(t: &[char], from: usize, to: usize) -> Vec<Init> {
    let mut out = Vec::new();
    let mut i = from;
    while i < to {
        if t[i] != '*' {
            i += 1;
            continue;
        }
        // `* NAME = ...;` with a type before the `*`.
        let j = skip_ws(t, i + 1);
        let Some((ns, ne)) = ident_at(t, j) else {
            i += 1;
            continue;
        };
        let k = skip_ws(t, ne);
        if k >= to || t[k] != '=' || (k + 1 < t.len() && t[k + 1] == '=') {
            i += 1;
            continue;
        }
        // the token before `*` must be an identifier (a type), not an expression's operand
        let mut b = i;
        while b > from && t[b - 1].is_whitespace() {
            b -= 1;
        }
        if b == from || !is_ident(t[b - 1]) {
            i += 1;
            continue;
        }
        let v = skip_ws(t, k + 1);
        let mut cast = None;
        let mut p = v;
        if p < to && t[p] == '(' {
            let mut q = p + 1;
            while q < to && t[q] != ')' && t[q] != ';' {
                q += 1;
            }
            if q >= to || t[q] != ')' {
                i += 1;
                continue;
            }
            let inner: String = t[p + 1..q].iter().collect();
            let inner = inner.trim().to_string();
            if !inner.ends_with('*') || inner.contains('(') {
                i += 1;
                continue;
            }
            cast = Some(cs(&inner));
            p = skip_ws(t, q + 1);
        }
        let Some((ss, se)) = ident_at(t, p) else {
            i += 1;
            continue;
        };
        let e = skip_ws(t, se);
        if e >= to || t[e] != ';' {
            i += 1;
            continue;
        }
        out.push(Init { init_start: v, init_end: e, pointer: t[ns..ne].to_vec(), cast, symbol: t[ss..se].to_vec() });
        i = e;
    }
    out
}

/// The outermost `do {`, `for (...) {` or `while (...) {` of `t[body..]` whose block holds `at`: (statement start,
/// line start).
fn enclosing_loop(t: &[char], body: usize, at: usize) -> Option<usize> {
    let mut best = None;
    for kw in ["do", "for", "while"] {
        for p in word_hits(t, &cs(kw), body, at) {
            // the block's `{`
            let mut q = p + kw.len();
            if kw != "do" {
                q = skip_ws(t, q);
                if q >= at || t[q] != '(' {
                    continue;
                }
                let mut d = 0i32;
                while q < at {
                    if t[q] == '(' {
                        d += 1;
                    } else if t[q] == ')' {
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                    }
                    q += 1;
                }
                q += 1;
            }
            q = skip_ws(t, q);
            if q >= at || t[q] != '{' {
                continue;
            }
            let mut d = 0i32;
            let mut inside = true;
            for &c in &t[q..at] {
                if c == '{' {
                    d += 1;
                } else if c == '}' {
                    d -= 1;
                    if d == 0 {
                        inside = false;
                        break;
                    }
                }
            }
            if inside && best.map_or(true, |b| p < b) {
                best = Some(p);
            }
        }
    }
    best
}

fn line_start(t: &[char], p: usize) -> usize {
    let mut s = p;
    while s > 0 && t[s - 1] != '\n' {
        s -= 1;
    }
    s
}

/// The run of statements after the declaration that name the pointer, at the declaration's own brace depth:
/// (insert point of `do {`, end just after the last statement's `;`).
fn use_run(t: &[char], from: usize, pointer: &[char], limit: usize) -> Option<(usize, usize)> {
    // the declaration's block ends where depth drops below zero
    let mut d = 0i32;
    let mut block_end = limit;
    for (k, &c) in t[from..limit].iter().enumerate() {
        if c == '{' {
            d += 1;
        } else if c == '}' {
            d -= 1;
            if d < 0 {
                block_end = from + k;
                break;
            }
        }
    }
    let hits = word_hits(t, pointer, from, block_end);
    let first = *hits.first()?;
    let last = *hits.last()?;
    // statement start of the first use: after the previous `;`, `{` or `}`
    let mut s = first;
    while s > from && !matches!(t[s - 1], ';' | '{' | '}') {
        s -= 1;
    }
    let s = skip_ws(t, s);
    // end of the last use's statement
    let mut e = last;
    let mut depth = 0i32;
    while e < block_end {
        match t[e] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ';' if depth == 0 => break,
            _ => {}
        }
        e += 1;
    }
    if e >= block_end {
        return None;
    }
    // the run must be balanced
    let mut b = 0i32;
    for &c in &t[s..=e] {
        if c == '{' {
            b += 1;
        } else if c == '}' {
            b -= 1;
            if b < 0 {
                return None;
            }
        }
    }
    (b == 0).then_some((s, e + 1))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let t = source;
    let Some(open) = (start..end).find(|&i| t[i] == '{') else { return vec![] };
    let mut zero = cs("zero");
    let mut n = 2;
    while !word_hits(t, &zero, 0, t.len()).is_empty() {
        zero = cs(&format!("zero{n}"));
        n += 1;
    }
    let zs: String = zero.iter().collect();
    let mut out = Vec::new();
    for init in pointer_inits(t, open + 1, end) {
        if !array_extern(t, &init.symbol) {
            continue;
        }
        let Some(lp) = enclosing_loop(t, open + 1, init.init_start) else { continue };
        let sym: String = init.symbol.iter().collect();
        let cast: String = match &init.cast {
            Some(c) => c.iter().collect(),
            None => "void *".to_string(),
        };
        let replaced = format!("({cast})((u8 *){sym} + {zs})");
        let ls = line_start(t, lp);
        let indent: String = t[ls..lp].iter().collect();
        let indent = if indent.trim().is_empty() { indent } else { String::new() };
        let run = use_run(t, init.init_end + 1, &init.pointer, end);
        for wrap in [false, true] {
            let mut edits: Vec<(usize, usize, String)> = vec![
                (open + 1, open + 1, format!("\n s32 {zs};")),
                (ls, ls, format!("{indent}{zs} = 0;\n")),
                (init.init_start, init.init_end, replaced.clone()),
            ];
            if wrap {
                let Some((s, e)) = run else { continue };
                edits.push((s, s, "do {\n".to_string()));
                edits.push((e, e, " } while (0);".to_string()));
            }
            edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
            let mut next: Vec<char> = t.to_vec();
            for (s, e, text) in edits {
                next.splice(s..e, text.chars());
            }
            if next != t {
                out.push((cs("symbol_pointer_zero_offset"), next));
            }
        }
        if out.len() >= 6 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_pointer_zero_offset.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern u8 D_80132850[];\nextern s32 n;\nvoid f(s32 *c) {\n s32 i;\n i = 0;\n do {\n  { typedef struct { u8 r, g, b; } RGB; RGB *out = (RGB *)D_80132850;\n  out->r = c[0];\n  out->g = c[1];\n  out->b = c[2]; }\n  i++;\n } while (i < n);\n}\n";

    #[test]
    fn offsets_the_symbol_and_wraps_the_stores() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 2);
        let plain: String = res[0].1.iter().collect();
        assert!(plain.contains("RGB *out = (RGB *)((u8 *)D_80132850 + zero);"));
        assert!(plain.contains("\n zero = 0;\n do {"));
        assert!(plain.contains("void f(s32 *c) {\n s32 zero;"));
        assert!(!plain.contains("while (0)"));
        let both: String = res[1].1.iter().collect();
        assert!(both.contains("do {\nout->r = c[0];\n  out->g = c[1];\n  out->b = c[2]; } while (0); }"), "{both}");
    }

    #[test]
    fn leaves_pointers_outside_loops_and_non_arrays() {
        let outside = "extern u8 T[];\nvoid f(void) { u8 *p = (u8 *)T; p[1] = 2; }\n";
        assert!(variants(&cs(outside), &cs("f")).is_empty());
        let scalar = "extern s32 G;\nvoid f(s32 n) { do { s32 *p = (s32 *)G; p[1] = 2; } while (--n); }\n";
        assert!(variants(&cs(scalar), &cs("f")).is_empty());
    }
}
