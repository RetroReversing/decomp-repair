//! Rust-only repair: byte offsets stepped beside a loop's counter (`*(s16 *)(base + off)`, `off += 4;`) written as a pointer
//! per offset set at the top of the loop body and indexed by the counter.
//!
//! ```text
//! s32 offY = 14;                                    for (i = 0; i <= n; i++) {
//! s32 offX = 12;                                        u8 *offXBase = bytes + (12);
//! for (i = 0; i <= n; i++) {                            u8 *offYBase = bytes + (14);
//!     f(*(s16 *)(bytes + offX),             ->          f(*(s16 *)(offXBase + i * 4),
//!       *(s16 *)(bytes + offY) + y, i, 0);                *(s16 *)(offYBase + i * 4) + y, i, 0);
//!     offX += 4;                                    }
//!     offY += 4;
//! }
//! ```
//!
//! Two offsets stepped in the body are two bivs for GCC 2.7.2's loop.c, and eliminating them ties the order of their
//! reduced pointers' set-ups to the order of their increments: the set-up of the biv met last in the body comes first in
//! the preheader (`loop_iv_list` is built by prepending), and each pointer's increment lands where its biv's was. A target
//! whose last set-up reuses the base's register in place (`addiu $s1, $s1, 0xc`) while that pointer's increment comes
//! after the other's (in the branch's delay slot, the other's before the `jal`) cannot be had from any order of the two
//! increments. Indexed by the one counter, both are givs of one biv: their set-ups and increments are emitted in the same
//! list order, the later one in the body first in both. A giv's add value cannot be `reg + const`
//! (`simplify_giv_expr` refuses the sum of two invariants unless both are constants), so the `+ 12` has to be in a
//! register of its own: a pointer set at the body's top is a loop invariant that loop.c moves to the preheader, after the
//! loop's entry test, where the target computes it. On a 948-instruction N64 menu loop (SN GCC 2.7.2, `-O2`) this closed
//! the two volume-bar loops, 20 to 10 to 0; written with the counter but the constant in the load's displacement instead
//! (`*(s16 *)(bytes + i * 4 + 12)`) it scored 610, and with one pointer per row (`&rows[i + 3]`) 670.
//!
//! Offered for `for (I = 0; ...; I++)` loops whose body uses each offset only as `B + O` for one pointer local `B` the loop
//! never writes, and steps it once, as `O += STEP;` at the body's top level after every use, with no `continue` or `goto`
//! in the body; `O` is set once before the loop (`T O = INIT;` or `O = INIT;`) and mentioned nowhere else, and `INIT` and
//! `STEP` are constants (literals, `sizeof`, casts). One child: every offset of the loop at once.

use super::csource::sub;
use super::integer_repair_support::{edit, view_with_defines, IDENT};
use super::pattern_repairs::{close, finditer, group, re, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_offset_invariant_bases",
    families: &["loop_offset_invariant_bases"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

const FAMILY: &str = "loop_offset_invariant_bases";
const LIMIT: usize = 6;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}

fn mentions(clean: &[char], lo: usize, hi: usize, name: &str) -> Vec<(usize, usize)> {
    finditer(&re(&format!(r"(?<![\w.>]){}\b", esc(name))), clean, lo, hi).iter().map(|m| span(m, 0)).collect()
}

/// A constant integer expression: literals, `sizeof (...)`, casts and arithmetic, no variable.
fn constant(text: &str) -> bool {
    let t: Text = cs(text);
    let no_sizeof = sub(&re(r"\bsizeof\s*\(\s*[^()]*\)"), &t, &[]);
    let no_cast = sub(&re(&format!(r"\(\s*(?:(?:unsigned|signed|const)\s+)*{IDENT}\s*\)")), &no_sizeof, &[]);
    let no_hex = sub(&re(r"\b0[xX][0-9a-fA-F]+[uUlL]*\b"), &no_cast, &[]);
    let rest = s(&sub(&re(r"\b[0-9]+[uUlL]*\b"), &no_hex, &[]));
    !text.trim().is_empty() && rest.chars().all(|c| " \t\n()+-*<>".contains(c))
}

fn atom(text: &str) -> bool {
    text.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// Whether `at` is at the top level of the block opened at `open` and starts a statement.
fn statement_start(clean: &[char], open: usize, at: usize) -> bool {
    let (mut depth, mut parens) = (0i64, 0i64);
    for &c in &clean[open + 1..at] {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            '(' => parens += 1,
            ')' => parens -= 1,
            _ => {}
        }
    }
    if depth != 0 || parens != 0 {
        return false;
    }
    let before = clean[open..at].iter().rev().find(|c| !c.is_whitespace()).copied();
    matches!(before, Some(';') | Some('{') | Some('}'))
}

/// The removal span of the statement `[a, b)`: its whole line when it has one to itself.
fn line_span(source: &[char], a: usize, b: usize) -> (usize, usize) {
    let start = source[..a].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let alone_before = source[start..a].iter().all(|c| *c == ' ' || *c == '\t');
    let stop = source[b..].iter().position(|&c| c == '\n').map(|k| b + k);
    match stop {
        Some(nl) if alone_before && source[b..nl].iter().all(|c| *c == ' ' || *c == '\t') => (start, nl + 1),
        _ => (a, b),
    }
}

/// The innermost block around `at` (inside `[lo, hi)`): the span between its braces.
fn enclosing(clean: &[char], lo: usize, hi: usize, at: usize) -> (usize, usize) {
    let mut depth = 0i64;
    for k in (lo..at).rev() {
        match clean[k] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    return (k + 1, close(clean, k, '{', '}').map_or(hi, |c| c - 1));
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    (lo, hi)
}

struct Offset {
    name: String,
    init: String,
    init_span: (usize, usize),
    step: String,
    step_span: (usize, usize),
    base: String,
    uses: Vec<(usize, usize)>,
}

fn pointer_type(clean: &[char], lo: usize, hi: usize, base: &str) -> Option<String> {
    let decl = re(&format!(r"((?:(?:const|unsigned|signed|struct)\s+)*{IDENT})\s*(\*+)\s*{}\s*[=;]", esc(base)));
    let m = finditer(&decl, clean, lo, hi).into_iter().next()?;
    Some(format!("{} {}", s(group(clean, &m, 1)), s(group(clean, &m, 2))))
}

fn rewrite_loop(source: &[char], clean: &[char], lo: usize, hi: usize, for_at: usize) -> Option<Text> {
    let header = re(&format!(r"for\s*\(\s*({IDENT})\s*=\s*0\s*;[^;{{}}]*;\s*(?:({IDENT})\s*\+\+|\+\+\s*({IDENT})|({IDENT})\s*\+=\s*1)\s*\)\s*\{{"));
    let m = header.match_at(clean, for_at)?;
    let counter = s(group(clean, &m, 1));
    let stepped: String = [2, 3, 4].iter().find_map(|&k| m[2 * k].map(|_| s(group(clean, &m, k))))?;
    if stepped != counter {
        return None;
    }
    let open = span(&m, 0).1 - 1;
    let end = close(clean, open, '{', '}')?;
    let body = (open + 1, end - 1);
    if re(r"\b(?:continue|goto)\b").search(&clean[body.0..body.1], 0).is_some() {
        return None;
    }
    // the counter is only stepped by the header
    let counter_writes = re(&format!(r"(?<![\w.>]){}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{0}\b|(?<![\w.>]){0}\s*(?:\+\+|--)", esc(&counter)));
    if counter_writes.search(&clean[body.0..body.1], 0).is_some() {
        return None;
    }
    let step_re = re(&format!(r"({IDENT})\s*\+=\s*([^;{{}}]+?)\s*;"));
    let mut offsets: Vec<Offset> = vec![];
    for sm in finditer(&step_re, clean, body.0, body.1) {
        let (sa, sb) = span(&sm, 0);
        if !statement_start(clean, open, sa) {
            continue;
        }
        let name = s(group(clean, &sm, 1));
        let step = s(group(clean, &sm, 2)).trim().to_string();
        if name == counter || !constant(&step) {
            continue;
        }
        let uses_re = re(&format!(r"({IDENT})\s*\+\s*{}\b", esc(&name)));
        let uses: Vec<Vec<Option<usize>>> = finditer(&uses_re, clean, body.0, sa);
        if uses.is_empty() {
            continue;
        }
        let base = s(group(clean, &uses[0], 1));
        if uses.iter().any(|u| s(group(clean, u, 1)) != base) {
            continue;
        }
        // every mention of the offset in the block holding the loop (the offset is declared there, or the function's
        // own local is mentioned nowhere else in the function): its set-up, the uses, the step
        let (blo, bhi) = enclosing(clean, lo, hi, for_at);
        let all = mentions(clean, blo, bhi, &name);
        let declared_here = re(&format!(r"{IDENT}\s+{}\s*=", esc(&name))).search(&clean[blo..bhi], 0).is_some();
        if !declared_here && mentions(clean, lo, hi, &name).len() != all.len() {
            continue;
        }
        let use_spans: Vec<(usize, usize)> = uses.iter().map(|u| span(u, 0)).collect();
        let in_use = |p: usize| use_spans.iter().any(|&(a, b)| a <= p && p < b) || (sa <= p && p < sb);
        let outside: Vec<&(usize, usize)> = all.iter().filter(|&&(p, _)| !in_use(p)).collect();
        if outside.len() != 1 || outside[0].0 >= for_at {
            continue;
        }
        let at = outside[0].0;
        let init_re = re(&format!(r"(?:(?:(?:unsigned|signed|const)\s+)*{IDENT}\s+)?{}\s*=(?!=)\s*([^;{{}}]+?)\s*;", esc(&name)));
        let Some(im) = finditer(&init_re, clean, blo, for_at).into_iter().find(|im| {
            let (a, b) = span(im, 0);
            a <= at && at < b
        }) else {
            continue;
        };
        let init = s(group(clean, &im, 1)).trim().to_string();
        if !constant(&init) {
            continue;
        }
        // the base: a pointer local the loop never writes or takes the address of
        if pointer_type(clean, lo, hi, &base).is_none() {
            continue;
        }
        let base_writes = re(&format!(r"(?<![\w.>]){}\s*(?:[-+]?=(?!=)|\+\+|--)|(?:\+\+|--|(?&))\s*{0}\b", esc(&base)));
        if base_writes.search(&clean[body.0..body.1], 0).is_some() {
            continue;
        }
        // nothing in the body after the step reads the offset
        if all.iter().any(|&(p, _)| p >= sb && p < body.1) {
            continue;
        }
        offsets.push(Offset { name, init, init_span: span(&im, 0), step, step_span: (sa, sb), base, uses: use_spans });
    }
    if offsets.is_empty() {
        return None;
    }
    offsets.sort_by_key(|o| o.init_span.0);
    let indent: String = {
        let after = &source[open + 1..];
        let nl = after.iter().position(|&c| c == '\n')?;
        after[nl + 1..].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
    };
    let mut edits: Vec<Edit> = vec![];
    let mut decls = String::new();
    for o in &offsets {
        let fresh = format!("{}Base", o.name);
        // a name of its own in the block holding the loop (a sibling block's loop may have the same one)
        let (blo, bhi) = enclosing(clean, lo, hi, for_at);
        if !mentions(clean, blo, bhi, &fresh).is_empty() {
            return None;
        }
        let ty = pointer_type(clean, lo, hi, &o.base)?;
        let init = if atom(&o.init) { o.init.clone() } else { format!("({})", o.init) };
        decls.push_str(&format!("\n{indent}{ty}{fresh} = {} + {init};", o.base));
        let step = if atom(&o.step) { o.step.clone() } else { format!("({})", o.step) };
        for &(a, b) in &o.uses {
            edits.push((a, b, cs(&format!("{fresh} + {counter} * {step}"))));
        }
        let (ra, rb) = line_span(source, o.step_span.0, o.step_span.1);
        edits.push((ra, rb, vec![]));
        let (ia, ib) = line_span(source, o.init_span.0, o.init_span.1);
        edits.push((ia, ib, vec![]));
    }
    edits.push((open + 1, open + 1, cs(&decls)));
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, defines)) = view_with_defines(source, name) else { return vec![] };
    let _ = &defines;
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let mut out: Vec<Text> = vec![];
    let mut all_at_once = source.to_vec();
    let fors: Vec<usize> = finditer(&re(r"\bfor\s*\("), clean, lo, hi).iter().map(|m| span(m, 0).0).collect();
    for &at in &fors {
        if let Some(t) = rewrite_loop(source, clean, lo, hi, at) {
            out.push(t);
        }
    }
    // every such loop at once (two volume bars drawn the same way)
    if out.len() > 1 {
        for _ in 0..fors.len() {
            let Some((p, _)) = view_with_defines(&all_at_once, name) else { break };
            let (l, h) = (p.opening + 1, p.end.saturating_sub(1));
            let next = finditer(&re(r"\bfor\s*\("), &p.clean, l, h).iter().map(|m| span(m, 0).0).find_map(|at| rewrite_loop(&all_at_once, &p.clean, l, h, at));
            match next {
                Some(t) => all_at_once = t,
                None => break,
            }
        }
        out.insert(0, all_at_once);
    }
    let mut seen: Vec<Text> = vec![];
    out.into_iter()
        .filter(|t| t.as_slice() != source && !seen.contains(t) && {
            seen.push(t.clone());
            true
        })
        .take(LIMIT)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_offset_invariant_bases.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 n, s32 y) {\n    s32 i;\n\n    {\n        u8 *bytes = (u8 *)&D_8008B20C;\n        s32 offY = 3 * (s32)sizeof(Pos) + (s32)sizeof(s16);\n        s32 offX = 3 * (s32)sizeof(Pos);\n\n        for (i = 0; i <= n; i++) {\n            g(*(s16 *)(bytes + offX),\n              *(s16 *)(bytes + offY) + y, i + 0x3B, 0);\n            offX += (s32)sizeof(Pos);\n            offY += (s32)sizeof(Pos);\n        }\n    }\n}\n";

    #[test]
    fn indexes_both_offsets_from_pointers_set_in_the_body() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        let t = s(&res[0].1);
        let want = "        u8 *bytes = (u8 *)&D_8008B20C;\n\n        for (i = 0; i <= n; i++) {\n            u8 *offYBase = bytes + (3 * (s32)sizeof(Pos) + (s32)sizeof(s16));\n            u8 *offXBase = bytes + (3 * (s32)sizeof(Pos));\n            g(*(s16 *)(offXBase + i * ((s32)sizeof(Pos))),\n              *(s16 *)(offYBase + i * ((s32)sizeof(Pos))) + y, i + 0x3B, 0);\n        }\n";
        assert!(t.contains(want), "{t}");
    }

    #[test]
    fn leaves_an_offset_read_after_the_loop_or_a_body_with_continue() {
        let after = SRC.replace("        }\n    }\n}\n", "        }\n        g(offX);\n    }\n}\n");
        let res = variants(&cs(&after), &cs("f"));
        assert!(res.iter().all(|(_, t)| !s(t).contains("offXBase")), "{res:?}");
        let cont = SRC.replace("            offX += (s32)sizeof(Pos);\n", "            if (y) continue;\n            offX += (s32)sizeof(Pos);\n");
        assert!(variants(&cs(&cont), &cs("f")).is_empty());
    }

    #[test]
    fn takes_two_blocks_that_reuse_the_offsets_names() {
        let inner = &SRC[SRC.find("    {\n").unwrap()..SRC.rfind("}\n").unwrap()];
        let src = format!("void f(s32 n, s32 y) {{\n    s32 i;\n\n{inner}{}}}\n", inner.replace("3 * ", "2 * "));
        let res = variants(&cs(&src), &cs("f"));
        assert!(!res.is_empty(), "{src}");
        let t = s(&res[0].1);
        assert_eq!(t.matches("u8 *offXBase = bytes + ").count(), 2, "{t}");
        assert!(t.contains("bytes + (2 * (s32)sizeof(Pos))") && !t.contains("offX +="), "{t}");
    }

    #[test]
    fn leaves_a_loop_whose_counter_starts_elsewhere() {
        let src = SRC.replace("for (i = 0;", "for (i = 1;");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }
}
