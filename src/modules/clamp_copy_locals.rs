//! Rust-only repair: a local clamped in place (`if (v < 0) v = 0;`) clamped as a copy of its own instead, the reads after
//! the clamp going to the copy.
//!
//! ```text
//! if (a < 0) a = 0;                       if (a < 0) a = 0;
//! if (b < 0) b = 0;                       b_c = b; if (b_c < 0) b_c = 0;
//! cmd->w0 = F6 | (a & 0x3FF) << 14        cmd->w0 = F6 | (a & 0x3FF) << 14
//!              | (b & 0x3FF) << 2;   ->                | (b_c & 0x3FF) << 2;
//! if (d < 0) d = 0;                       d_c = d; if (d_c < 0) d_c = 0;
//! if (c < 0) c = 0;                       c_c = c; if (c_c < 0) c_c = 0;
//! cmd->w1 = (d & 0x3FF) << 14 | ...;      cmd->w1 = (d_c & 0x3FF) << 14 | ...;
//! ```
//!
//! A value read from a global into a local and clamped in place is one web the allocator keeps in one register from
//! the load to the last use. The game clamped a copy (or the compiler's combine saw the clamped value as a new
//! pseudo), which lets the loaded value die at the copy and the clamped one live only until the command's words are
//! stored. In a 2,900-instruction N64 renderer (SN GCC 2.8.1) the four clamps of a fill-rectangle command written as
//! one in place and three copies scored 2,000 better than all four in place (the first is the one the target keeps in
//! place, so it is not always the first that stays).
//!
//! Read: `if (v OP K) v = K;` (braces or none) where `v` is a declared integer local clamped once in the function, not
//! address-taken, and read after the clamp in the same block before it is next assigned. Offered: each clamp alone, every
//! clamp but the first of each block, and every clamp. The copy is declared at the head of the clamp's block.
//!
//! Also read: `if (COND) { v = K; }` where `COND` does not read `v` (the clamp tests the value `v` was made from, as in
//! `red = (s16)x; out[0] = red; ... if ((s16)x >= 0x100) { red = 0xFF; } out[0] = red;`) and `v` is assigned earlier in
//! the clamp's block. Copying `v` there ends the first value's life at the copy, so it no longer crosses what sits
//! between (a 173-instruction N64 shading loop, SN GCC 2.7.2 -O1: `red` lived across two float-to-int conversions whose
//! scratch register (`fix_truncsfsi2`'s clobber, given by local-alloc) was `$a0`, which pushed `red` to `$a1`; the
//! target's `red` is block-local and its clamped copy takes `$a0`). Such a clamp is offered alone and, as one more
//! child, with every one-statement `if` body of the function unbraced (`if_body_unbrace`): the copy costs insn UIDs
//! that, in that loop, cost loop.c a hoist, and the braces' notes gave them back (475 -> 0; neither step improves
//! alone).
use super::csource::sub;
use super::integer_repair_support::{address_taken, edit, view, IDENT, INTEGER};
use super::pattern_repairs::{close, finditer, group, re, re_m};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "clamp_copy_locals",
    families: &["clamp_copy_locals"],
    needs: &["source", "name"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "clamp_copy_locals";
const MAX_CLAMPS: usize = 12;
const NUM: &str = r"-?\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";

type Text = Vec<char>;
type Edit = (usize, usize, Text);

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn word(name: &str) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){}(?!\w)", s(&escape(&cs(name)))))
}

struct Clamp {
    /// the `{` of the block it sits in
    block: usize,
    /// the test reads another value than the clamped local
    foreign: bool,
    edits: Vec<Edit>,
    decl: Edit,
}

/// The `{` of the innermost block around `at` (not before `lo`).
fn enclosing(clean: &[char], at: usize, lo: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = at;
    while i > lo {
        i -= 1;
        match clean[i] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

fn type_of(clean: &[char], lo: usize, hi: usize, v: &str) -> Option<String> {
    let e = s(&escape(&cs(v)));
    let decl = re(&format!(r"(?<![\w])({INTEGER})\s+((?:[^;(){{}}*\[\]]*,\s*)?){e}\s*(?:;|=[^;]*;|,)"));
    let m = finditer(&decl, clean, lo, hi).into_iter().next()?;
    Some(s(group(clean, &m, 1)))
}

fn clamps(part: &super::integer_repair_support::View) -> Vec<Clamp> {
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let shape = re(&format!(
        r"\bif\s*\(\s*(?P<v>{IDENT})\s*(?P<op><=|>=|<|>)\s*(?P<k>{NUM})\s*\)\s*(?:\{{\s*(?P=v)\s*=\s*{NUM}\s*;\s*\}}|(?P=v)\s*=\s*{NUM}\s*;)"
    ));
    // (start, end, clamped local, the test reads another value)
    let mut all: Vec<(usize, usize, String, bool)> =
        finditer(&shape, clean, lo, hi).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), s(group(clean, m, 1)), false)).collect();
    all.extend(foreign_clamps(clean, lo, hi));
    all.sort();
    let mut out: Vec<Clamp> = vec![];
    for (a, b, v, foreign) in all.iter().cloned() {
        if all.iter().filter(|o| o.2 == v).count() != 1 || address_taken(part.body(), &cs(&v)) {
            continue;
        }
        let line = clean[..a].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
        if !clean[line..a].iter().all(|c| *c == ' ' || *c == '\t') {
            continue;
        }
        let Some(ty) = type_of(clean, lo, hi, &v) else { continue };
        let Some(block) = enclosing(clean, a, lo) else { continue };
        let Some(block_end) = close(clean, block, '{', '}') else { continue };
        let assign_before = re_m(&format!(r"^[ \t]*{}[ \t]*=[^=]", s(&escape(&cs(&v)))));
        if foreign && finditer(&assign_before, clean, block + 1, a).is_empty() {
            continue;
        }
        // the reads after the clamp, up to the next plain assignment of the local
        let assign = re_m(&format!(r"^[ \t]*{}[ \t]*=[^=]", s(&escape(&cs(&v)))));
        let stop = finditer(&assign, clean, b, block_end - 1).first().map_or(block_end - 1, |x| x[0].unwrap());
        let reads = finditer(&word(&v), clean, b, stop);
        if reads.is_empty() {
            continue;
        }
        let copy = format!("{v}_c");
        if word(&copy).search(clean, 0).is_some() {
            continue;
        }
        let indent = s(&clean[line..a]);
        let clamp_text = s(&clean[a..b]);
        let renamed = s(&sub(&word(&v), &cs(&clamp_text), &cs(&copy)));
        let mut edits: Vec<Edit> = vec![(a, b, cs(&format!("{copy} = {v};\n{indent}{renamed}")))];
        for r in reads {
            edits.push((r[0].unwrap(), r[1].unwrap(), cs(&copy)));
        }
        out.push(Clamp { block, foreign, edits, decl: (block + 1, block + 1, cs(&format!("\n{indent}{ty} {copy};"))) });
        if out.len() >= MAX_CLAMPS {
            break;
        }
    }
    out
}

/// `if (COND) { v = K; }` / `if (COND) v = K;` whose `COND` does not read `v`: (start, end, v, true).
fn foreign_clamps(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize, String, bool)> {
    let head = re(r"(?<![\w.>])if\s*\(");
    let body = re(&format!(r"\s*(?:\{{\s*({IDENT})\s*=\s*{NUM}\s*;\s*\}}|({IDENT})\s*=\s*{NUM}\s*;)"));
    let mut out = vec![];
    for m in finditer(&head, clean, lo, hi) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        let Some(cond_end) = close(clean, b - 1, '(', ')') else { continue };
        let Some(t) = body.match_at(clean, cond_end) else { continue };
        let k = if t[2].is_some() { 1 } else { 2 };
        let v = s(group(clean, &t, k));
        if word(&v).search(&clean[b..cond_end - 1], 0).is_some() {
            continue;
        }
        let end = t[1].unwrap();
        if end > hi {
            continue;
        }
        out.push((a, end, v, true));
    }
    out
}

fn apply(source: &[char], picked: &[&Clamp]) -> Text {
    let mut edits: Vec<Edit> = vec![];
    for c in picked {
        edits.extend(c.edits.iter().cloned());
        edits.push(c.decl.clone());
    }
    edit(source, &edits)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let found = clamps(&part);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |text: Text, out: &mut Vec<(Text, Text)>| {
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((cs(FAMILY), text));
        }
    };
    for c in &found {
        let text = apply(source, &[c]);
        push(text.clone(), &mut out);
        if c.foreign {
            if let Some(unbraced) = super::if_body_unbrace::unbrace_all(&text, name) {
                push(unbraced, &mut out);
            }
        }
    }
    if found.len() > 1 {
        let mut blocks: Vec<usize> = vec![];
        let rest: Vec<&Clamp> = found
            .iter()
            .filter(|c| {
                if blocks.contains(&c.block) {
                    true
                } else {
                    blocks.push(c.block);
                    false
                }
            })
            .collect();
        if rest.len() > 1 || (rest.len() == 1 && found.len() > 2) {
            push(apply(source, &rest), &mut out);
        }
        let every: Vec<&Clamp> = found.iter().collect();
        push(apply(source, &every), &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "clamp_copy_locals.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(GfxCmd *cmd) {\n    s32 a = g1;\n    s32 b, c, d;\n    b = g2;\n    c = g3;\n    d = g4;\n    {\n        if (a < 0) {\n            a = 0;\n        }\n        if (b < 0) {\n            b = 0;\n        }\n        cmd->w0 = ((a & 0x3FF) << 14) | ((b & 0x3FF) << 2);\n        if (d < 0) d = 0;\n        if (c < 0) c = 0;\n        cmd->w1 = ((d & 0x3FF) << 14) | ((c & 0x3FF) << 2);\n    }\n}\n";

    #[test]
    fn offers_each_clamp_all_but_the_first_and_all() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 6, "{res:?}");
        let rest = s(&res[4].1);
        assert!(rest.contains("a = 0;") && !rest.contains("a_c"), "{rest}");
        assert!(rest.contains("b_c = b;\n        if (b_c < 0) {\n            b_c = 0;\n        }"), "{rest}");
        assert!(rest.contains("((b_c & 0x3FF) << 2)") && rest.contains("((a & 0x3FF) << 14)"), "{rest}");
        assert!(rest.contains("d_c = d;\n        if (d_c < 0) d_c = 0;"), "{rest}");
        assert!(rest.contains("((d_c & 0x3FF) << 14) | ((c_c & 0x3FF) << 2)"), "{rest}");
        assert!(rest.contains("    s32 b_c;") && rest.contains("    s32 d_c;") && rest.contains("    s32 c_c;"), "{rest}");
        assert!(s(&res[5].1).contains("a_c = a;"));
    }

    #[test]
    fn leaves_a_clamp_nothing_reads_and_a_local_clamped_twice() {
        let unread = SRC.replace("cmd->w0 = ((a & 0x3FF) << 14) | ((b & 0x3FF) << 2);", "cmd->w0 = 1;");
        let res = variants(&cs(&unread), &cs("f"));
        assert!(res.iter().all(|(_, t)| !s(t).contains("a_c")), "{res:?}");
        let twice = SRC.replace("        cmd->w0 =", "        if (a > 255) a = 255;\n        cmd->w0 =");
        let res = variants(&cs(&twice), &cs("f"));
        assert!(res.iter().all(|(_, t)| !s(t).contains("a_c")), "{res:?}");
    }

    #[test]
    fn stops_at_the_next_assignment() {
        let src = SRC.replace("        cmd->w1 =", "        d = 1;\n        cmd->w1 =");
        let res = variants(&cs(&src), &cs("f"));
        assert!(res.iter().all(|(_, t)| !s(t).contains("d_c")), "{res:?}");
    }
    #[test]
    fn copies_a_clamp_tested_on_another_value_and_offers_it_unbraced() {
        let src = "void f(void) {\n    s16 rgb[3];\n    s32 tmp0;\n    u16 red;\n    do {\n        tmp0 = g();\n        red = (s16)tmp0; rgb[0] = red;\n        rgb[1] = h();\n        if (t < 0.0f) {\n            t = 0.0f;\n        }\n        if ((s16)tmp0 >= 0x100) { red = 0xFF; }\n        rgb[0] = red;\n        out(rgb);\n    } while (k());\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 2, "{res:?}");
        let copy = s(&res[0].1);
        assert!(copy.contains("red_c = red;\n        if ((s16)tmp0 >= 0x100) { red_c = 0xFF; }\n        rgb[0] = red_c;"), "{copy}");
        assert!(copy.contains("red = (s16)tmp0; rgb[0] = red;") && copy.contains("    do {\n        u16 red_c;"), "{copy}");
        let unbraced = s(&res[1].1);
        assert!(unbraced.contains("if ((s16)tmp0 >= 0x100) red_c = 0xFF;") && unbraced.contains("if (t < 0.0f) t = 0.0f;"), "{unbraced}");
        // not a clamp: nothing set the local before the test in that block
        let unset = src.replace("        red = (s16)tmp0; rgb[0] = red;\n", "        rgb[0] = 1;\n");
        assert!(variants(&cs(&unset), &cs("f")).is_empty());
    }
}
