//! member_subscript_pointer_local: an element read `X->M[I]` inside a loop, read through a pointer local the function
//! already walks the same member with (`P = Y->M;` elsewhere): `P = X->M + I;` on the line before, and `*P` in the
//! read.
//!
//! The case (a quad-drawing routine of an N64 game, SN GCC 2.7.2 -O2, 3719 instructions): each of five loops copied a
//! mesh vertex `D_80091BE0[obj->unk30 + q->v[0].x]->v[q->v[0].y]` into a stack struct before a matrix transform. The
//! target's loops kept the matrix row addresses `+4 .. +0x28` in registers and read the translation `+0x30`
//! symbolically; the subscripted read kept `+0x30` instead and lost `+0x28`, a different set of loop-invariant
//! addresses in every loop (score 117465). Read through the pointer local the earlier loops already used
//! (`v = D_80091BE0[...]->v + q->v[0].y; XF(d, *v)`), loop.c chose the target's set in all five (6109).
//! Hypothesis, not confirmed in loop.c: the element address computed as its own statement gives the movable scan a
//! different insn count and order of candidates, which moves the threshold at which the matrix addresses stop being
//! hoisted.
//!
//! The pointer local is reused only where its value cannot be observed: it must not appear in the loop that holds the
//! read, and the first mention after that loop must assign it (or there is none).

use super::csource::{code_only, find};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "member_subscript_pointer_local",
    families: &["member_subscript_pointer_local"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "member_subscript_pointer_local";
const MAX_SINGLE: usize = 6;
const KEYWORDS: [&str; 12] = ["if", "while", "for", "switch", "return", "else", "do", "case", "default", "goto", "break", "continue"];

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn ident_at(t: &[char], i: usize) -> Option<usize> {
    if i < t.len() && (t[i].is_ascii_alphabetic() || t[i] == '_') {
        let mut e = i;
        while e < t.len() && word(t[e]) {
            e += 1;
        }
        Some(e)
    } else {
        None
    }
}

/// Index of the bracket that closes the one opening at `open`, within `[open, end)`.
fn close(t: &[char], open: usize, end: usize) -> Option<usize> {
    let (o, c) = (t[open], if t[open] == '[' { ']' } else { ')' });
    let mut depth = 0i32;
    for (k, &ch) in t.iter().enumerate().take(end).skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// Index of the bracket that opens the one closing at `shut`.
fn open_of(t: &[char], shut: usize, start: usize) -> Option<usize> {
    let (c, o) = (t[shut], if t[shut] == ']' { '[' } else { '(' });
    let mut depth = 0i32;
    let mut k = shut + 1;
    while k > start {
        k -= 1;
        if t[k] == c {
            depth += 1;
        } else if t[k] == o {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// Start of the postfix expression ending just before `at` (identifiers, `[..]`, `(..)` groups, `->`, `.`), or `None`
/// for a call or nothing.
fn postfix_start(t: &[char], at: usize, start: usize) -> Option<usize> {
    let mut i = at;
    loop {
        while i > start && t[i - 1] == ' ' {
            i -= 1;
        }
        if i <= start {
            return None;
        }
        let c = t[i - 1];
        if c == ']' {
            i = open_of(t, i - 1, start)?;
            continue;
        }
        if c == ')' {
            let o = open_of(t, i - 1, start)?;
            if o > start && (word(t[o - 1]) || t[o - 1] == ']' || t[o - 1] == ')') {
                return None; // a call
            }
            i = o;
        } else if word(c) {
            while i > start && word(t[i - 1]) {
                i -= 1;
            }
            if t[i].is_ascii_digit() {
                return None;
            }
        } else {
            return None;
        }
        // Continue through `->` or `.` to the left.
        let mut j = i;
        while j > start && t[j - 1] == ' ' {
            j -= 1;
        }
        if j >= start + 2 && t[j - 2] == '-' && t[j - 1] == '>' {
            i = j - 2;
        } else if j > start && t[j - 1] == '.' {
            i = j - 1;
        } else {
            return Some(i);
        }
    }
}

fn plain(text: &[char]) -> bool {
    let s: String = text.iter().collect();
    !(s.contains("++") || s.contains("--") || s.contains('{') || s.contains(';') || {
        let b: Vec<char> = s.chars().collect();
        b.iter().enumerate().any(|(k, &c)| {
            c == '=' && b.get(k + 1) != Some(&'=') && (k == 0 || !"=!<>".contains(b[k - 1]))
        })
    }) && !has_call(text)
}

fn has_call(text: &[char]) -> bool {
    let mut k = 0;
    while k < text.len() {
        if let Some(e) = ident_at(text, k) {
            let mut j = e;
            while j < text.len() && text[j] == ' ' {
                j += 1;
            }
            if j < text.len() && text[j] == '(' {
                let w: String = text[k..e].iter().collect();
                if w != "sizeof" {
                    return true;
                }
            }
            k = e;
        } else {
            k += 1;
        }
    }
    false
}

fn mentions(t: &[char], name: &[char], a: usize, b: usize) -> Vec<usize> {
    let mut out = vec![];
    let n = name.len();
    let mut k = a;
    while k + n <= b {
        if t[k..k + n] == *name && (k == 0 || !word(t[k - 1])) && (k + n >= t.len() || !word(t[k + n])) {
            let before = k >= 1 && (t[k - 1] == '.' || (k >= 2 && t[k - 2] == '-' && t[k - 1] == '>'));
            if !before {
                out.push(k);
            }
            k += n;
        } else {
            k += 1;
        }
    }
    out
}

fn is_assignment(t: &[char], at: usize, n: usize, b: usize) -> bool {
    let mut j = at + n;
    while j < b && t[j] == ' ' {
        j += 1;
    }
    j + 1 < b && t[j] == '=' && t[j + 1] != '='
}

/// The innermost `{` before `at` within `[start, at)`.
fn enclosing_open(t: &[char], at: usize, start: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut k = at;
    while k > start {
        k -= 1;
        match t[k] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    return Some(k);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

/// The innermost enclosing loop body `(open, close)` around `at`.
fn loop_body(t: &[char], at: usize, start: usize, end: usize) -> Option<(usize, usize)> {
    let mut pos = at;
    while let Some(open) = enclosing_open(t, pos, start) {
        let mut h = open;
        while h > start && t[h - 1].is_whitespace() {
            h -= 1;
        }
        let shut = close_brace(t, open, end)?;
        if h > start && t[h - 1] == ')' {
            if let Some(o) = open_of(t, h - 1, start) {
                let mut w = o;
                while w > start && t[w - 1] == ' ' {
                    w -= 1;
                }
                let mut s = w;
                while s > start && word(t[s - 1]) {
                    s -= 1;
                }
                let kw: String = t[s..w].iter().collect();
                if kw == "while" || kw == "for" {
                    return Some((open, shut));
                }
            }
        } else if h >= start + 2 && t[h - 2] == 'd' && t[h - 1] == 'o' && (h < start + 3 || !word(t[h - 3])) {
            return Some((open, shut));
        }
        pos = open;
    }
    None
}

fn close_brace(t: &[char], open: usize, end: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in t.iter().enumerate().take(end).skip(open) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// The identifier an expression starts from (`D_tab` of `D_tab[i]->v`).
fn root(x: &str) -> String {
    x.trim_start_matches(|c: char| c == '(' || c == '*' || c == ' ').chars().take_while(|&c| word(c)).collect()
}

/// Pointer locals the function sets from a member: `P = Y->M;` gives `(P, M, root of Y)`. The root keeps a member
/// of the same name in another struct (`q->v[0]` beside `mesh->v`) from being read through `P`.
fn walkers(t: &[char], start: usize, end: usize) -> Vec<(Vec<char>, Vec<char>, String)> {
    let mut out: Vec<(Vec<char>, Vec<char>, String)> = vec![];
    let mut k = start;
    while k < end {
        if t[k] != ';' {
            k += 1;
            continue;
        }
        // The statement ending at k: back to the previous `;`, `{`, `}`.
        let mut s = k;
        while s > start && !";{}".contains(t[s - 1]) {
            s -= 1;
        }
        let stmt: Vec<char> = t[s..k].iter().copied().collect();
        let txt: String = stmt.iter().collect();
        let txt = txt.trim();
        if let Some(eq) = txt.find('=') {
            let (lhs, rhs) = (txt[..eq].trim(), txt[eq + 1..].trim());
            let lhs_ok = !lhs.is_empty() && lhs.chars().all(word) && !lhs.chars().next().unwrap().is_ascii_digit();
            if lhs_ok && !rhs.starts_with('=') {
                if let Some(arrow) = rhs.rfind("->") {
                    let m = &rhs[arrow + 2..];
                    if !m.is_empty() && m.chars().all(word) && !rhs[..arrow].is_empty() {
                        let pair = (cs(lhs), cs(m), root(&rhs[..arrow]));
                        if !out.contains(&pair) {
                            out.push(pair);
                        }
                    }
                }
            }
        }
        k += 1;
    }
    out
}

fn declared_pointer(t: &[char], name: &[char], start: usize, end: usize) -> bool {
    for at in mentions(t, name, start, end) {
        let mut j = at;
        while j > start && t[j - 1] == ' ' {
            j -= 1;
        }
        if j > start && t[j - 1] == '*' {
            let mut e = at + name.len();
            while e < end && t[e] == ' ' {
                e += 1;
            }
            if e < end && (t[e] == ';' || t[e] == ',' || t[e] == '=') {
                return true;
            }
        }
    }
    false
}

struct Site {
    line: usize,
    at: usize,
    end: usize,
    insert: String,
    read: String,
}

fn sites(source: &[char], name: &[char]) -> Vec<Site> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let t = code_only(source);
    if t.len() != source.len() {
        return vec![];
    }
    let mut out: Vec<Site> = vec![];
    let walk = walkers(&t, start, end);
    for (p, m, base) in &walk {
        if base.is_empty() {
            continue;
        }
        if !declared_pointer(&t, p, start, end) {
            continue;
        }
        let pat: Vec<char> = cs(&format!("->{}", m.iter().collect::<String>()));
        let mut k = start;
        while k + pat.len() < end {
            if t[k..k + pat.len()] != *pat {
                k += 1;
                continue;
            }
            let after = k + pat.len();
            let mut b = after;
            while b < end && t[b] == ' ' {
                b += 1;
            }
            if b >= end || t[b] != '[' || (after < end && word(t[after])) {
                k += 1;
                continue;
            }
            let Some(rb) = close(&t, b, end) else { break };
            let Some(xs) = postfix_start(&t, k, start) else {
                k = rb;
                continue;
            };
            let x = &source[xs..k];
            if root(&x.iter().collect::<String>()) != *base {
                k = rb;
                continue;
            }
            let idx = &source[b + 1..rb];
            // Not an address (`&X->M[I]`) and not written (`X->M[I] = `, `++`).
            let mut pre = xs;
            while pre > start && t[pre - 1] == ' ' {
                pre -= 1;
            }
            let mut post = rb + 1;
            while post < end && t[post] == ' ' {
                post += 1;
            }
            let written = post + 1 < end
                && ((t[post] == '=' && t[post + 1] != '=')
                    || (t[post] == '+' && t[post + 1] == '+')
                    || (t[post] == '-' && t[post + 1] == '-')
                    || ("+-*/%&|^".contains(t[post]) && t[post + 1] == '='));
            if (pre > start && t[pre - 1] == '&') || written || !plain(x) || !plain(idx) || x.is_empty() {
                k = rb;
                continue;
            }
            // The statement's line: it must start a plain statement (an expression or a macro call).
            let mut ls = xs;
            while ls > start && t[ls - 1] != '\n' {
                ls -= 1;
            }
            let lead: String = t[ls..xs].iter().collect();
            let first = lead.trim_start();
            let ok_line = match ident_at(&cs(first), 0) {
                Some(e) => {
                    let w: String = first.chars().take(e).collect();
                    !KEYWORDS.contains(&w.as_str()) && !first.contains('{') && !first.contains('}')
                }
                None => false,
            };
            let indent: String = lead.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            if !ok_line || first.is_empty() {
                k = rb;
                continue;
            }
            // Inside a loop that never mentions the pointer, and the next mention after that loop assigns it.
            let Some((lo, lc)) = loop_body(&t, xs, start, end) else {
                k = rb;
                continue;
            };
            if !mentions(&t, p, lo, lc).is_empty() {
                k = rb;
                continue;
            }
            if let Some(&next) = mentions(&t, p, lc, end).first() {
                if !is_assignment(&t, next, p.len(), end) {
                    k = rb;
                    continue;
                }
            }
            let idx_s: String = idx.iter().collect::<String>().trim().to_string();
            let simple = idx_s.chars().all(|c| word(c) || "->.[]".contains(c));
            let x_s: String = x.iter().collect::<String>().trim().to_string();
            let p_s: String = p.iter().collect();
            let m_s: String = m.iter().collect();
            let insert = if simple {
                format!("{indent}{p_s} = {x_s}->{m_s} + {idx_s};\n")
            } else {
                format!("{indent}{p_s} = {x_s}->{m_s} + ({idx_s});\n")
            };
            let bare = post < end && (t[post] == ',' || t[post] == ')' || t[post] == ';');
            let read = if bare { format!("*{p_s}") } else { format!("(*{p_s})") };
            if !out.iter().any(|s| s.line == ls) {
                out.push(Site { line: ls, at: xs, end: rb + 1, insert, read });
            }
            k = rb;
        }
    }
    out.sort_by_key(|s| s.at);
    out
}

fn apply(source: &[char], chosen: &[&Site]) -> Vec<char> {
    let mut out = source.to_vec();
    let mut order: Vec<&&Site> = chosen.iter().collect();
    order.sort_by_key(|s| std::cmp::Reverse(s.at));
    for s in order {
        out.splice(s.at..s.end, cs(&s.read));
        out.splice(s.line..s.line, cs(&s.insert));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let found = sites(source, name);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    if found.len() > 1 {
        let all: Vec<&Site> = found.iter().collect();
        out.push((cs(FAMILY), apply(source, &all)));
    }
    for s in found.iter().take(MAX_SINGLE) {
        let child = apply(source, &[s]);
        if !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(FAMILY), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_subscript_pointer_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "typedef struct { short x, y, z, p; } SV;
typedef struct { unsigned short count, id; SV v[1]; } Mesh;
typedef struct { unsigned char c0[4]; struct { short x, y, z; } v[4]; } Quad;
extern Mesh *D_tab[];
extern void use(SV *d, SV s);
void f(Quad *q, int base, SV *d) {
    SV *v;
    v = D_tab[base]->v;
    while (q->c0[3] != 0) {
        use(d, v[0]);
        v++;
        q++;
    }
    while (q->c0[3] != 0) {
        use(d, D_tab[base + q->v[0].x]->v[q->v[0].y]);
        d++;
        q++;
    }
}
";

    fn texts(v: &[(Vec<char>, Vec<char>)]) -> Vec<String> {
        v.iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn reads_the_element_through_the_walking_pointer() {
        let out = texts(&variants(&cs(SRC), &cs("f")));
        assert_eq!(out.len(), 1);
        assert!(out[0].contains(
            "        v = D_tab[base + q->v[0].x]->v + q->v[0].y;\n        use(d, *v);"
        ));
    }

    #[test]
    fn keeps_the_pointer_when_the_loop_uses_it() {
        let src = SRC.replace("        d++;\n        q++;\n    }\n}", "        d++;\n        v++;\n    }\n}");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }

    #[test]
    fn keeps_the_pointer_when_read_after_the_loop() {
        let src = SRC.replace("        q++;\n    }\n}", "        q++;\n    }\n    use(d, *v);\n}");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_writes_and_addresses() {
        let w = SRC.replace("use(d, D_tab[base + q->v[0].x]->v[q->v[0].y]);", "D_tab[base]->v[q->v[0].y] = *d;");
        assert!(variants(&cs(&w), &cs("f")).is_empty());
        let a = SRC.replace("use(d, D_tab[base + q->v[0].x]->v[q->v[0].y]);", "use(&D_tab[base]->v[q->v[0].y], *d);");
        assert!(variants(&cs(&a), &cs("f")).is_empty());
    }

    #[test]
    fn offers_every_site_together() {
        let src = SRC.replace(
            "        d++;\n        q++;\n    }\n}",
            "        d++;\n        q++;\n    }\n    while (q->c0[3] != 0) {\n        use(d, D_tab[base]->v[q->v[1].y]);\n        q++;\n    }\n}",
        );
        let out = texts(&variants(&cs(&src), &cs("f")));
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("v = D_tab[base + q->v[0].x]->v + q->v[0].y;") && out[0].contains("v = D_tab[base]->v + q->v[1].y;"));
    }
}
