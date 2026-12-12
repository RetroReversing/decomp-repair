//! Rust-only repair: a braced block's leading statements held in a `do { } while (0)`, ahead of its closing run of
//! simple statements.
//!
//! ```text
//! if (T.active > 0) {                         if (T.active > 0) {
//!     g(T.d, v);                                  do { g(T.d, v);
//!     T.vx = T.vx * 255 / 256 + a;          ->    T.vx = T.vx * 255 / 256 + a;
//!     T.vy += (h(T.len) - T.vy) >> 3;             T.vy += (h(T.len) - T.vy) >> 3; } while (0);
//!     out[0] = R.vx;                              out[0] = R.vx;
//!     out[1] = R.vy;                              out[1] = R.vy;
//! }                                           }
//! ```
//!
//! The loop's end note does two things in GCC 2.7.2. cse stops at `NOTE_INSN_LOOP_END` (cse.c, "Don't cse out the end of a
//! loop"), so the statements after it compute an index or an address again where the target does, without a label in the
//! output; and the first scheduler makes the insn after a loop note depend on everything before it, so the closing copies
//! stay below the last store of the fenced run instead of being interleaved with it. A fence around the closing statements
//! instead (`scheduling_scope`) moves the wrong boundary: it also keeps the run's own loads below its earlier stores. On a
//! 565-instruction N64 rope update (SN GCC 2.7.2, `-O2`), after `record_offset_view_run`, the fence from the block's first
//! statement to its last velocity update took 774 to 104; one starting later scored 424 to 834, and one around the update
//! alone 1919.
//!
//! Offered for every braced block with at least two fenced statements and at most six closing simple statements, when the
//! fenced part declares nothing, holds no label or `case`, and has no `break` or `continue` that would leave the new loop.
//! The longest fence comes first.

use super::goto_structure_repairs::Arena;
use super::integer_repair_support::{edit, view_with_defines, IDENT};
use super::pattern_repairs::{re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "block_head_fence",
    families: &["block_head_fence"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

const FAMILY: &str = "block_head_fence";
const LIMIT: usize = 32;
const PER_BLOCK: usize = 4;
const MIN_FENCED: usize = 2;
const MAX_CLOSING: usize = 6;

type Text = Vec<char>;

fn is_decl(text: &[char]) -> bool {
    re(&format!(
        r"^\s*(?:(?:const|volatile|unsigned|signed|struct|register|static|extern|typedef)\s+)*{IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*(?:=|;|\[|,)"
    ))
    .match_at(text, 0)
    .is_some()
}

/// Whether the fenced statements hold a `break` or `continue` outside any loop or switch of their own: inside the new
/// `do { } while (0)` it would leave the fence instead.
fn escapes(a: &Arena, ids: &[usize]) -> bool {
    a.walked(ids).iter().any(|&(x, inside)| a.sts[x].kind == "jump" && !inside)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, _defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(closing) = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    let (lo, hi) = (part.opening + 1, closing);
    let mut arena = Arena::empty();
    let Ok(root) = arena.parse(clean, lo, hi) else { return vec![] };
    let mut lists = vec![];
    arena.blocks(root, &mut lists);
    let fenced_already = re(r"^do\s*\{");
    let mut out: Vec<Text> = vec![];
    for &list in &lists {
        let braced = list == root
            || arena.sts.iter().any(|st| [&st.then, &st.other, &st.body].into_iter().flatten().any(|p| p.list == list && p.block));
        let ids = arena.lists[list].clone();
        if !braced || ids.len() < MIN_FENCED + 1 {
            continue;
        }
        let text = |x: usize| &clean[arena.sts[x].start..arena.sts[x].end];
        let first = ids.iter().take_while(|&&x| arena.sts[x].kind == "simple" && is_decl(text(x))).count();
        let n = ids.len();
        let mut made = 0;
        for k in (first + MIN_FENCED..n).rev() {
            if made >= PER_BLOCK || n - k > MAX_CLOSING {
                break;
            }
            let fenced = &ids[first..k];
            let closing = &ids[k..];
            if closing.iter().any(|&x| arena.sts[x].kind != "simple" || is_decl(text(x))) {
                break;
            }
            if fenced.iter().any(|&x| arena.sts[x].kind == "simple" && is_decl(text(x)))
                || arena.walked(fenced).iter().any(|&(x, _)| matches!(arena.sts[x].kind, "label" | "case"))
                || escapes(&arena, fenced)
                || (fenced.len() == 1 && fenced_already.match_at(text(fenced[0]), 0).is_some())
            {
                continue;
            }
            let (a, b) = (arena.sts[fenced[0]].start, arena.sts[fenced[fenced.len() - 1]].end);
            let edits: Vec<Edit> = vec![(a, a, cs("do { ")), (b, b, cs(" } while (0);"))];
            out.push(edit(source, &edits));
            made += 1;
        }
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
        "block_head_fence.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    const SRC: &str = "void f(s32 i, s32 a) {\n    s32 t;\n\n    t = i & 3;\n    if (D_80001000[i].active > 0) {\n        g(D_80001000[i].d, a);\n        D_80001000[i].vx = D_80001000[i].vx * 255 / 256 + a;\n        D_80001000[i].vy += (h(D_80001000[i].len) - D_80001000[i].vy) >> 3;\n        D_801E19C4 = D_80001000[i].vx;\n        D_801E19C8 = D_80001000[i].vy;\n    }\n}\n";

    #[test]
    fn fences_the_head_of_the_block_before_its_closing_copies() {
        let kids: Vec<String> = variants(&cs(SRC), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect();
        let want = "        do { g(D_80001000[i].d, a);\n        D_80001000[i].vx = D_80001000[i].vx * 255 / 256 + a;\n        D_80001000[i].vy += (h(D_80001000[i].len) - D_80001000[i].vy) >> 3; } while (0);\n        D_801E19C4 = D_80001000[i].vx;\n";
        assert!(kids.iter().any(|t| t.contains(want)), "{kids:#?}");
        // the longest fence first
        assert!(kids[0].contains("D_80001000[i].vx; } while (0);\n        D_801E19C8"), "{kids:#?}");
    }

    #[test]
    fn leaves_a_head_that_breaks_out_or_declares() {
        let looped = "void f(s32 a) {\n    while (1) {\n        if (a) break;\n        a = g(a);\n        a = h(a);\n        D_801E19C4 = a;\n    }\n}\n";
        let kids: Vec<String> = variants(&cs(looped), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect();
        assert!(kids.iter().all(|t| !t.contains("do { if (a) break;")), "{kids:#?}");
        let declares = SRC.replace("        g(D_80001000[i].d, a);\n", "        g(D_80001000[i].d, a);\n        s32 x = a;\n");
        let kids: Vec<String> = variants(&cs(&declares), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect();
        assert!(kids.iter().all(|t| !t.contains("s32 x = a; } while") && !t.contains("do { g(D_80001000[i].d, a);\n        s32 x")), "{kids:#?}");
    }
}
