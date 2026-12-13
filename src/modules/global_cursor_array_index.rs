//! Rust-only repair: an m2c byte cursor over a global table, written as the table indexed by the loop's own counter.
//!
//! ```text
//! extern s16 D_8007177C;                         extern s16 D_8007177C[];
//! char *var_s0;                                  (gone)
//! var_s3 = 0;                                    var_s3 = 0;
//! var_s0 = &D_8007177C;                          (gone)
//! while (1) { if (var_s3 < n) {                  while (1) { if (var_s3 < n) {
//!     *(s16 *)var_s0 = x;                    ->      D_8007177C[var_s3] = x;
//!     y = *(s16 *)var_s0;                            y = D_8007177C[var_s3];
//!     var_s0 += 2;                                   (gone)
//!     var_s3 += 1; ...                               var_s3 += 1; ...
//! ```
//!
//! m2c turns `table[i]` in a loop into a pointer that starts at `&table` and moves by the element size, read as
//! `*(T *)p`, because the induction-variable pass of the compiler gave it that shape. The game wrote the index: the
//! cursor was a second pseudo kept live across the whole loop (an extra saved register, an extra `addiu` per pass), and
//! the table was an array, not a lone `T`. On a 2,000-instruction N64 model drawer (SN GCC 2.8.1, `-O2`) the two
//! 320-entry screen-coordinate tables written as `D_x[i]` were 390 points closer than the two cursors.
//!
//! Offered for `extern T G;` (a plain integer or float) and a local `p` declared as a pointer, when:
//! - the function mentions `G` only in the one statement `p = &G;`, and `p` only in that statement, its declaration,
//!   the one step `p += size(T);` and reads or writes `*(T *)p` that sit between the two;
//! - a counter `i` stepped by one in the same run of statements as `p`'s step, written nowhere else but by
//!   `i = 0;` statements before `p = &G;` (the last one in the same block, nothing between it and the assignment
//!   touching `i`), so `p == &G[i]` at every read.
//! The cursor and its step are removed, each `*(T *)p` becomes `G[i]` and the extern becomes `extern T G[];`. One child
//! for every cursor together and one for each alone.

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_cursor_array_index",
    families: &["global_cursor_array_index"],
    needs: &["source", "name"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "global_cursor_array_index";
const LIMIT: usize = 6;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}

fn squash(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn size_of(ty: &str) -> Option<usize> {
    Some(match ty {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => 1,
        "s16" | "u16" | "short" | "unsigned short" | "signed short" => 2,
        "s32" | "u32" | "int" | "unsigned int" | "signed int" | "f32" | "float" => 4,
        _ => return None,
    })
}

fn number(t: &str) -> Option<usize> {
    let t = t.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        usize::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

/// A whole-line statement: `(start, end)` of the line including its newline.
type Line = (usize, usize);

struct Plan {
    edits: Vec<Edit>,
}

/// Brace depth never goes below zero in `t` (no block the text started in is closed).
fn stays_in_block(t: &[char]) -> bool {
    let mut depth = 0i64;
    for &c in t {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth < 0 {
                return false;
            }
        }
    }
    true
}

/// The start of the line before the line that starts at `at`.
fn prev_line(clean: &[char], at: usize, lo: usize) -> Option<usize> {
    if at <= lo + 1 {
        return None;
    }
    let end = at - 1;
    Some(clean[lo..end].iter().rposition(|&c| c == '\n').map_or(lo, |q| lo + q + 1))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let externs = re_m(&format!(r"^[ \t]*extern\s+((?:unsigned\s+|signed\s+)?[A-Za-z_]\w*)\s+({IDENT})\s*;[ \t]*\n?"));
    let mut plans: Vec<Plan> = vec![];
    for ext in finditer(&externs, clean, 0, part.opening) {
        let ty = squash(&s(group(clean, &ext, 1)));
        let global = s(group(clean, &ext, 2));
        let Some(size) = size_of(&ty) else { continue };
        let g = esc(&global);
        // the only mentions of the global: the extern and `p = &G;`
        let mention = re(&format!(r"(?<![\w.>]){g}\b"));
        let all = finditer(&mention, clean, 0, clean.len());
        let assign = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*&\s*{g}\s*;[ \t]*\n"));
        let assigns = finditer(&assign, clean, lo, hi);
        if assigns.len() != 1 || all.len() != 2 {
            continue;
        }
        let a = &assigns[0];
        let (a_start, a_end) = (a[0].unwrap(), a[1].unwrap());
        let cursor = s(group(clean, a, 2));
        let c = esc(&cursor);
        // the cursor: declared as a pointer, mentioned only where this family expects it
        let decl = re_m(&format!(r"^[ \t]*(?:char|u8|s8|void|unsigned char|signed char)\s*\*\s*{c}\s*;[ \t]*\n"));
        let decls = finditer(&decl, clean, lo, hi);
        if decls.len() != 1 {
            continue;
        }
        let d: Line = (decls[0][0].unwrap(), decls[0][1].unwrap());
        let step_re = re_m(&format!(r"^[ \t]*{c}\s*\+=\s*(0[xX][0-9a-fA-F]+|[0-9]+)[uU]?\s*;[ \t]*\n"));
        let steps = finditer(&step_re, clean, lo, hi);
        if steps.len() != 1 || number(&s(group(clean, &steps[0], 1))) != Some(size) {
            continue;
        }
        let st: Line = (steps[0][0].unwrap(), steps[0][1].unwrap());
        let deref = re(&format!(r"\*\s*\(\s*{}\s*\*\s*\)\s*{c}\b", ty.split(' ').map(esc).collect::<Vec<_>>().join(r"\s+")));
        let derefs = finditer(&deref, clean, lo, hi);
        let total = finditer(&re(&format!(r"(?<![\w.>]){c}\b")), clean, lo, hi).len();
        // declaration + assignment + step + every deref
        if derefs.is_empty() || total != 3 + derefs.len() {
            continue;
        }
        if derefs.iter().any(|m| m[0].unwrap() < a_end || m[0].unwrap() >= st.0) {
            continue;
        }
        // the counter: stepped by one beside the cursor
        let run_re = re_m(&format!(r"^[ \t]*({IDENT})\s*(?:\+=\s*(0[xX][0-9a-fA-F]+|[0-9]+)[uU]?|\+\+)\s*;[ \t]*\n"));
        let by_one = |m: &[Option<usize>]| m[4].is_none() || number(&s(group(clean, m, 2))) == Some(1);
        let mut counters: Vec<String> = vec![];
        let mut at = st.0;
        while let Some(ls) = prev_line(clean, at, lo) {
            let Some(m) = run_re.match_at(clean, ls) else { break };
            if m[1] != Some(at) {
                break;
            }
            if by_one(&m) {
                counters.push(s(group(clean, &m, 1)));
            }
            at = ls;
        }
        let mut next = st.1;
        while let Some(m) = run_re.match_at(clean, next) {
            if by_one(&m) {
                counters.push(s(group(clean, &m, 1)));
            }
            next = m[1].unwrap();
        }
        let mut chosen: Option<String> = None;
        for counter in counters {
            if counter == cursor {
                continue;
            }
            let i = esc(&counter);
            let writes = re(&format!(
                r"(?<![\w.>]){i}\s*(?:=(?!=)|\+=|-=|\*=|/=|\|=|&=|\^=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{i}\b|(?&)\s*{i}\b"
            ));
            let hits = finditer(&writes, clean, lo, hi);
            // every write but the one step of `i` is a `i = 0;` before the cursor's assignment
            let step_i = re_m(&format!(r"^[ \t]*{i}\s*(?:\+=\s*1[uU]?|\+\+)\s*;[ \t]*\n"));
            let step_hits = finditer(&step_i, clean, lo, hi);
            if step_hits.len() != 1 {
                continue;
            }
            let zero = re_m(&format!(r"^[ \t]*{i}\s*=\s*0[uU]?\s*;[ \t]*\n"));
            let zeros: Vec<(usize, usize)> = finditer(&zero, clean, lo, a_start).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
            if hits.len() != zeros.len() + 1 {
                continue;
            }
            let Some(&(_, z_end)) = zeros.last() else { continue };
            let between = &clean[z_end..a_start];
            let mention_i = re(&format!(r"(?<![\w.>]){i}\b"));
            if !stays_in_block(between) || mention_i.search(between, 0).is_some() {
                continue;
            }
            chosen = Some(counter);
            break;
        }
        let Some(counter) = chosen else { continue };
        let mut edits: Vec<Edit> = vec![(a_start, a_end, vec![]), (st.0, st.1, vec![]), (d.0, d.1, vec![])];
        for m in &derefs {
            let (x, y) = span(m, 0);
            edits.push((x, y, cs(&format!("{global}[{counter}]"))));
        }
        // `extern T G;` -> `extern T G[];`
        let gspan = span(&ext, 2);
        edits.push((gspan.1, gspan.1, cs("[]")));
        plans.push(Plan { edits });
    }
    let mut out: Vec<(Text, Text)> = vec![];
    if plans.len() > 1 {
        let all: Vec<Edit> = plans.iter().flat_map(|p| p.edits.clone()).collect();
        out.push((cs(FAMILY), edit(source, &all)));
    }
    for p in &plans {
        out.push((cs(FAMILY), edit(source, &p.edits)));
    }
    out.retain(|(_, t)| t != source);
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_cursor_array_index.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern s16 D_A;\nextern s16 D_B;\nvoid f(s32 n) {\n    char *p;\n    char *q;\n    s32 i;\n    s16 v;\n    i = 0;\n    p = &D_A;\n    q = &D_B;\n    while (1) {\n        if (i < n) {\n            *(s16 *)p = g();\n            *(s16 *)q = h();\n            v = *(s16 *)p;\n            p += 2;\n            q += 2;\n            i += 1;\n        } else {\n            break;\n        }\n    }\n}\n";

    #[test]
    fn indexes_both_tables_by_the_counter() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 3, "together, then each alone");
        let t = s(&res[0].1);
        assert!(t.contains("extern s16 D_A[];\nextern s16 D_B[];\n"), "{t}");
        assert!(t.contains("D_A[i] = g();\n            D_B[i] = h();\n            v = D_A[i];\n            i += 1;"), "{t}");
        assert!(!t.contains("char *p;") && !t.contains("p += 2;") && !t.contains("&D_A"), "{t}");
        let one = s(&res[1].1);
        assert!(one.contains("extern s16 D_A[];\nextern s16 D_B;\n") && one.contains("*(s16 *)q = h();"), "{one}");
    }

    #[test]
    fn leaves_a_cursor_that_steps_by_another_size() {
        let src = SRC.replace("p += 2;", "p += 4;");
        let res = variants(&cs(&src), &cs("f"));
        assert!(res.iter().all(|(_, t)| s(t).contains("p += 4;")));
        assert_eq!(res.len(), 1);
    }

    #[test]
    fn leaves_a_global_used_elsewhere() {
        let src = SRC.replace("v = *(s16 *)p;", "v = D_A;");
        let res = variants(&cs(&src), &cs("f"));
        assert_eq!(res.len(), 1, "only the other table");
        assert!(s(&res[0].1).contains("extern s16 D_A;"));
    }

    #[test]
    fn leaves_a_counter_that_is_not_zero_at_the_start() {
        let src = SRC.replace("    i = 0;\n", "    i = 3;\n");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_cursor_read_after_its_step() {
        let src = SRC.replace("            i += 1;\n", "            i += 1;\n            v = *(s16 *)p;\n");
        let res = variants(&cs(&src), &cs("f"));
        assert_eq!(res.len(), 1, "only the other table");
    }
}
