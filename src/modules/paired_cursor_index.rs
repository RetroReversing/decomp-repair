//! Rust-only repair: a local cursor stepped beside a loop counter, also stepped in pairs inside the loop, written as
//! the table indexed by the counter.
//!
//! A segment loop over a polygon's points read `seg[0] = p[0]; seg[1] = p[1];` through a cursor that the `for`
//! header stepped with its counter (`for (i = 0, p = pts; i < n; i++, p++)`), and an arm that took two points at
//! once stepped both again (`i++; ... p++;`). GCC 2.7.2's loop pass (KMC, `-O2 -g`) makes the pointer itself from
//! `pts[i]` and sets it up after the loop's entry test; a user cursor is set before the test, so its load sat in the
//! test's delay slot. Written as `pts[i]` / `pts[i + 1]` with the arm's `i++` after its reads, an N64 collision
//! function (256 instructions) went 60 -> 0; the same with `i++` first (`pts[i - 1]`, `pts[i]`) scored 2020.
//!
//! Two children: the arm's counter step moved to where the cursor stepped (every read then indexes `I + k`), and a
//! literal translation that keeps the step where it was (reads between the two steps index `I + k - 1`).
//!
//! Conditions: the header is `for (I = 0, P = BASE; I < ...; I++, P++)` (either order in both lists); `P` is a
//! local pointer declared on its own, read nowhere outside the loop and inside it only as `P[N]`; every `P++;` in the
//! body follows an `I++;` in the same block with no brace and no other use of `I` between them; `I` and `BASE` are
//! written nowhere else in the body.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "paired_cursor_index",
    families: &["paired_cursor_index"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "paired_cursor_index";

type Edit = (usize, usize, Vec<char>);

fn text(x: &[char]) -> String {
    x.iter().collect()
}

fn word(name: &[char]) -> String {
    text(&escape(name))
}

/// The index of the brace closing the one at `open`.
fn closing(clean: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (k, &c) in clean.iter().enumerate().skip(open) {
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

fn index_text(base: &[char], counter: &[char], k: i64) -> Vec<char> {
    let (b, i) = (text(base), text(counter));
    cs(&match k {
        0 => format!("{b}[{i}]"),
        k if k > 0 => format!("{b}[{i} + {k}]"),
        k => format!("{b}[{i} - {}]", -k),
    })
}

fn parse_num(t: &[char]) -> Option<i64> {
    let s = text(t);
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

/// The names one `for` header gives: the counter, the cursor, the base, and the two names its step list steps.
struct Header<'a> {
    counter: &'a [char],
    cursor: &'a [char],
    base: &'a [char],
    steps: [&'a [char]; 2],
    span: (usize, usize),
}

/// One loop's children, or none when a condition fails.
fn rewrite(source: &[char], clean: &[char], lo: usize, hi: usize, h: &Header) -> Vec<Vec<char>> {
    let (cursor, base, counter) = (h.cursor, h.base, h.counter);
    let (c_name, i_name) = (text(cursor), text(counter));
    let steps: Vec<String> = h.steps.iter().map(|g| text(g)).collect();
    if !(steps.contains(&c_name) && steps.contains(&i_name)) || c_name == i_name || text(base) == c_name {
        return vec![];
    }
    let header = h.span;
    let open = header.1 - 1;
    let Some(close) = closing(clean, open) else { return vec![] };
    if close >= hi {
        return vec![];
    }
    let (cw, iw, bw) = (word(cursor), word(counter), word(base));
    // the cursor: a local pointer declared on its own line, used nowhere else outside the loop
    let decl_rx = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t]*\*[ \t]*{cw}[ \t]*;[ \t]*\n"));
    let decls = finditer(&decl_rx, clean, lo, hi);
    if decls.len() != 1 {
        return vec![];
    }
    let decl = span(&decls[0], 0);
    let use_rx = re(&format!(r"\b{cw}\b"));
    for u in finditer(&use_rx, clean, lo, hi) {
        let at = span(&u, 0).0;
        if !(at >= decl.0 && at < decl.1) && !(at >= header.0 && at <= close) {
            return vec![];
        }
    }
    let body = (open + 1, close);
    // the cursor's uses inside the body: `P[N]` reads and `P++;` steps
    let read_rx = re(&format!(r"\b{cw}\s*\[\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\]"));
    let step_rx = re(&format!(r"\b{cw}\s*(?:\+\+|\+=\s*1)\s*;"));
    let reads = finditer(&read_rx, clean, body.0, body.1);
    let p_steps = finditer(&step_rx, clean, body.0, body.1);
    if reads.is_empty() || finditer(&use_rx, clean, body.0, body.1).len() != reads.len() + p_steps.len() {
        return vec![];
    }
    // the base is not written in the body
    let base_write = re(&format!(r"\b{bw}\s*(?:\+\+|--|[-+*/%&|^]?=(?!=))|(?:\+\+|--)\s*{bw}\b"));
    if !finditer(&base_write, clean, body.0, body.1).is_empty() {
        return vec![];
    }
    // each `P++;` pairs with the nearest `I++;` before it in the same block; `I` is used nowhere else in the body
    let i_step_rx = re(&format!(r"\b{iw}\s*(?:\+\+|\+=\s*1)\s*;"));
    let i_use_rx = re(&format!(r"\b{iw}\b"));
    let i_steps = finditer(&i_step_rx, clean, body.0, body.1);
    if finditer(&i_use_rx, clean, body.0, body.1).len() != i_steps.len() || i_steps.len() != p_steps.len() {
        return vec![];
    }
    let mut pairs: Vec<((usize, usize), (usize, usize))> = vec![];
    for ps in &p_steps {
        let p = span(ps, 0);
        let Some(is) = i_steps.iter().map(|s| span(s, 0)).filter(|s| s.1 <= p.0).last() else { return vec![] };
        if clean[is.1..p.0].iter().any(|&c| c == '{' || c == '}') || pairs.iter().any(|(a, _)| *a == is) {
            return vec![];
        }
        pairs.push((is, p));
    }
    let mut parsed = vec![];
    for r in &reads {
        match parse_num(group(clean, r, 1)) {
            Some(k) => parsed.push((span(r, 0), k)),
            None => return vec![],
        }
    }
    // the header without the cursor: `for (I = 0; COND; I++)`
    let paren = clean[header.0..open].iter().position(|&c| c == '(').unwrap() + header.0;
    let cond_start = clean[paren..open].iter().position(|&c| c == ';').unwrap() + paren;
    let cond_end = clean[cond_start + 1..open].iter().position(|&c| c == ';').unwrap() + cond_start + 1;
    let close_paren = clean[header.0..open].iter().rposition(|&c| c == ')').unwrap() + header.0;
    let head: Vec<Edit> = vec![
        (paren + 1, cond_start, cs(&format!("{i_name} = 0"))),
        (cond_end + 1, close_paren, cs(&format!(" {i_name}++"))),
        (decl.0, decl.1, vec![]),
    ];
    let mut out = vec![];
    for moved in [true, false] {
        let mut edits = head.clone();
        for &(at, k) in &parsed {
            let lag = !moved && pairs.iter().any(|(is, p)| at.0 >= is.1 && at.1 <= p.0);
            edits.push((at.0, at.1, index_text(base, counter, if lag { k - 1 } else { k })));
        }
        for (is, p) in &pairs {
            if moved {
                edits.push((line_start(source, is.0), line_end(source, is.1), vec![]));
                edits.push((p.0, p.1, cs(&format!("{i_name}++;"))));
            } else {
                edits.push((line_start(source, p.0), line_end(source, p.1), vec![]));
            }
        }
        out.push(edit(source, &edits));
    }
    out
}

/// The start of the line holding `at` when only blanks precede it there, else `at`.
fn line_start(t: &[char], at: usize) -> usize {
    let mut k = at;
    while k > 0 && matches!(t[k - 1], ' ' | '\t') {
        k -= 1;
    }
    if k == 0 || t[k - 1] == '\n' { k } else { at }
}

/// Past the newline ending the line at `at` when only blanks follow it there, else `at`.
fn line_end(t: &[char], at: usize) -> usize {
    let mut k = at;
    while k < t.len() && matches!(t[k], ' ' | '\t') {
        k += 1;
    }
    if k < t.len() && t[k] == '\n' { k + 1 } else { at }
}

/// `variants(source, name)`: `(family, text)` for each loop's two spellings.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let id = IDENT;
    let head = re(&format!(
        r"\bfor\s*\(\s*(?:({id})\s*=\s*0\s*,\s*({id})\s*=\s*({id})|({id})\s*=\s*({id})\s*,\s*({id})\s*=\s*0)\s*;[^;{{}}]*;\s*({id})\s*\+\+\s*,\s*({id})\s*\+\+\s*\)\s*\{{"
    ));
    let mut out = vec![];
    for m in finditer(&head, clean, lo, hi) {
        let (counter, cursor, base) = if m[2].is_some() {
            (group(clean, &m, 1), group(clean, &m, 2), group(clean, &m, 3))
        } else {
            (group(clean, &m, 6), group(clean, &m, 4), group(clean, &m, 5))
        };
        let h = Header { counter, cursor, base, steps: [group(clean, &m, 7), group(clean, &m, 8)], span: span(&m, 0) };
        for t in rewrite(&part.source, clean, lo, hi, &h) {
            out.push((cs(FAMILY), t));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "paired_cursor_index.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"u8 hitTest(Vec3 *, Vec3 *);
u8 findHit(Vec3 *pts, s32 count, u32 flags) {
    Vec3 seg[2];
    Vec3 *p;
    s32 i;

    for (i = 0, p = pts; i < count; i++, p++) {
        if (flags & 0x100) {
            seg[0] = seg[1];
            seg[1] = p[0];
        } else {
            i++;
            seg[0] = p[0];
            seg[1] = p[1];
            p++;
        }
        if (hitTest(&seg[0], &seg[1])) {
            return 1;
        }
    }
    return 0;
}
"#;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("findHit")).iter().map(|(_, t)| text(t)).collect()
    }

    #[test]
    fn indexes_the_table_with_the_pair_step_after_its_reads() {
        let got = texts(SRC);
        assert_eq!(got.len(), 2, "{got:?}");
        let moved = &got[0];
        assert!(moved.contains("for (i = 0; i < count; i++) {"), "{moved}");
        assert!(moved.contains("seg[1] = pts[i];\n        } else {\n            seg[0] = pts[i];\n            seg[1] = pts[i + 1];\n            i++;\n        }"), "{moved}");
        assert!(!moved.contains("Vec3 *p;"), "{moved}");
        assert!(!moved.contains("p++"), "{moved}");
    }

    #[test]
    fn the_literal_child_keeps_the_step_and_lags_its_reads() {
        let lit = &texts(SRC)[1];
        assert!(lit.contains("i++;\n            seg[0] = pts[i - 1];\n            seg[1] = pts[i];\n        }"), "{lit}");
    }

    #[test]
    fn accepts_the_other_init_order() {
        let src = SRC.replace("for (i = 0, p = pts; i < count; i++, p++)", "for (p = pts, i = 0; i < count; p++, i++)");
        assert_eq!(texts(&src).len(), 2);
    }

    #[test]
    fn leaves_a_cursor_read_after_the_loop_alone() {
        let src = SRC.replace("    return 0;\n}", "    hitTest(p, p);\n    return 0;\n}");
        assert!(texts(&src).is_empty());
    }

    #[test]
    fn leaves_a_cursor_dereferenced_without_an_index_alone() {
        let src = SRC.replace("seg[1] = p[0];\n        } else", "seg[1] = *p;\n        } else");
        assert!(texts(&src).is_empty());
    }

    #[test]
    fn leaves_a_counter_read_between_the_steps_alone() {
        let src = SRC.replace("seg[0] = p[0];\n            seg[1] = p[1];", "seg[0] = p[0];\n            seg[1] = p[i];");
        assert!(texts(&src).is_empty());
    }
}
