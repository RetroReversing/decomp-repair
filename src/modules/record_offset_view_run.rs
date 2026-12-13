//! Rust-only repair: a run of `A[i].f` accesses read through one byte-offset local, `off = i * sizeof(T)` and
//! `(*(T *)((char *)A + off)).f`, from one statement to the end of its block (or to just before the block's trailing
//! re-reads of the record).
//!
//! ```text
//! sp20[0] = R.speed * m[0][1] / 4096;            off = i * (s32)sizeof(Rope);
//! if (R.active > 0) {                       ->   sp20[0] = (*(Rope *)((char *)D_801D2370 + off)).speed * m[0][1] / 4096;
//!     ... R.vy += (f(.. R.len ..) ..) >> 3;      if ((*(Rope *)((char *)D_801D2370 + off)).active > 0) {
//!     vel[0] = R.vx;                                 ... (*(Rope *)((char *)D_801D2370 + off)).vy += ...;
//! }                                                  vel[0] = R.vx;
//! ```
//!
//! (`#define R D_801D2370[i]` is read as the access it names.) GCC 2.7.2's cse keeps `i * 0x344` in one register only
//! within an extended basic block, and a path of at most nine skipped branches (`PATHLENGTH`, cse.c): every `x / 64` is a
//! branch around an `addiu`, so a long run of record reads computes the index again part way through, and the scheduler,
//! which compares two record accesses' offsets only when their base registers are the same pseudo, keeps a later load
//! behind an earlier store to another field. A user variable holding the byte offset is one pseudo for the whole run: the
//! loads move up past the stores the way the target has them, while the statements left on the plain index (the block's
//! closing copies) compute it afresh, as the target does after the run. On a 565-instruction N64 rope update (SN GCC 2.7.2,
//! `-O2`) the run from the second speed product to the last velocity update took 2044 to 394, from the first one 774
//! (which `block_head_fence` then took to 104); a byte-offset view on the last statement alone, which an earlier search
//! had found, scored 1949.
//!
//! Offered for an `extern T A[...]` record array (`T` not a scalar type) read as `A[i].` or through an object-like macro
//! `#define M A[i]`, with `i` a plain identifier never assigned or address-taken in the run and at least three accesses
//! in the function. Each statement of a braced block that holds an access starts a run; the run ends with the block's
//! last access, and again just before the trailing simple statements of the innermost last block that re-read it.

use super::goto_structure_repairs::{indent_of, Arena};
use super::integer_repair_support::{edit, view_with_defines, IDENT};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "record_offset_view_run",
    families: &["record_offset_view_run"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

const FAMILY: &str = "record_offset_view_run";
const LIMIT: usize = 24;
const MIN_ACCESSES: usize = 3;
const SCALARS: &[&str] = &[
    "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "char", "short", "int", "long", "float", "double",
    "unsigned", "signed", "void",
];

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}

/// One access of a record array: where its `A[i]` (or macro name) is, and which array and index it names.
struct Access {
    start: usize,
    end: usize,
    array: String,
    index: String,
}

fn is_decl(text: &[char]) -> bool {
    re(&format!(
        r"^\s*(?:(?:const|volatile|unsigned|signed|struct|register|static)\s+)*{IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*(?:=|;|\[|,)"
    ))
    .match_at(text, 0)
    .is_some()
}

/// The record arrays declared at file level outside the function, with their element type.
fn record_arrays(clean: &[char], skip: (usize, usize)) -> Vec<(String, String)> {
    let decl = re(&format!(r"(?m)^\s*extern\s+({IDENT})\s+({IDENT})\s*\[[^\]\n]*\]\s*;"));
    let mut out = vec![];
    for m in finditer(&decl, clean, 0, clean.len()) {
        let (a, _) = span(&m, 0);
        if a >= skip.0 && a < skip.1 {
            continue;
        }
        let ty = s(group(clean, &m, 1));
        if SCALARS.contains(&ty.as_str()) {
            continue;
        }
        out.push((s(group(clean, &m, 2)), ty));
    }
    out
}

/// `#define M A[i]` lines outside the function: the macro, the array and the index.
fn aliases(source: &[char], skip: (usize, usize)) -> Vec<(String, String, String)> {
    let define = re(&format!(r"(?m)^[ \t]*#[ \t]*define[ \t]+({IDENT})[ \t]+({IDENT})[ \t]*\[[ \t]*({IDENT})[ \t]*\][ \t]*$"));
    let mut out = vec![];
    for m in finditer(&define, source, 0, source.len()) {
        let (a, _) = span(&m, 0);
        if a >= skip.0 && a < skip.1 {
            continue;
        }
        out.push((s(group(source, &m, 1)), s(group(source, &m, 2)), s(group(source, &m, 3))));
    }
    out
}

/// Whether `index` is assigned (or stepped) in `text`.
fn assigned(text: &[char], index: &str) -> bool {
    let v = esc(index);
    re(&format!(r"(?<![\w.>]){v}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{v}\b|(?<![\w.>]){v}\s*(?:\+\+|--)"))
        .search(text, 0)
        .is_some()
}

/// The copies (`x = A[i].f;`) at the end of the innermost last block of `list`: where they start.
fn trailing_run(a: &Arena, list: usize, copies: &dyn Fn(usize, usize) -> bool) -> Option<usize> {
    let ids = &a.lists[list];
    let last = *ids.last()?;
    let st = &a.sts[last];
    if st.kind == "simple" {
        let mut k = ids.len();
        while k > 0 && a.sts[ids[k - 1]].kind == "simple" && copies(a.sts[ids[k - 1]].start, a.sts[ids[k - 1]].end) {
            k -= 1;
        }
        return (k < ids.len()).then(|| a.sts[ids[k]].start);
    }
    // one body only: an `if` without `else`, a block or a loop
    if st.other.is_some() {
        return None;
    }
    let part = st.then.clone().or_else(|| st.body.clone())?;
    if !part.block {
        return None;
    }
    trailing_run(a, part.list, copies)
}

fn fresh(clean: &[char], stem: &str) -> String {
    let mut name = stem.to_string();
    let mut n = 1;
    while re(&format!(r"\b{}\b", esc(&name))).search(clean, 0).is_some() {
        name = format!("{stem}_{n}");
        n += 1;
    }
    name
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, _defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(closing) = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    let (lo, hi) = (part.opening + 1, closing);
    let function = (part.opening, part.end);
    let arrays = record_arrays(clean, function);
    if arrays.is_empty() {
        return vec![];
    }
    let mut accesses: Vec<Access> = vec![];
    for (array, _) in &arrays {
        let direct = re(&format!(r"(?<![\w.>]){}\s*\[\s*({IDENT})\s*\]\s*\.", esc(array)));
        for m in finditer(&direct, clean, lo, hi) {
            let (a, b) = span(&m, 0);
            let end = (a..b).rev().find(|&k| clean[k] == ']').map_or(b, |k| k + 1);
            accesses.push(Access { start: a, end, array: array.clone(), index: s(group(clean, &m, 1)) });
        }
    }
    for (macro_, array, index) in aliases(source, function) {
        if !arrays.iter().any(|(a, _)| *a == array) {
            continue;
        }
        let named = re(&format!(r"(?<![\w.>]){}\s*\.", esc(&macro_)));
        for m in finditer(&named, clean, lo, hi) {
            let (a, _) = span(&m, 0);
            accesses.push(Access { start: a, end: a + macro_.chars().count(), array: array.clone(), index: index.clone() });
        }
    }
    accesses.sort_by_key(|x| x.start);
    let mut arena = Arena::empty();
    let Ok(root) = arena.parse(clean, lo, hi) else { return vec![] };
    let mut lists = vec![];
    arena.blocks(root, &mut lists);
    let mut groups: Vec<(String, String)> = vec![];
    for x in &accesses {
        if !groups.iter().any(|(a, i)| *a == x.array && *i == x.index) {
            groups.push((x.array.clone(), x.index.clone()));
        }
    }
    let mut out: Vec<Text> = vec![];
    for (array, index) in &groups {
        let ty = &arrays.iter().find(|(a, _)| a == array).unwrap().1;
        let mine: Vec<&Access> = accesses.iter().filter(|x| x.array == *array && x.index == *index).collect();
        if mine.len() < MIN_ACCESSES || re(&format!(r"(?&)\s*{}\b", esc(index))).search(&clean[lo..hi], 0).is_some() {
            continue;
        }
        let holds = |a: usize, b: usize| mine.iter().any(|x| x.start >= a && x.end <= b);
        // `lhs = <access>.field;` with no access on the left: a closing copy of one field
        let field = re(&format!(r"^\s*\.\s*{IDENT}\s*;\s*$"));
        let copies = |a: usize, b: usize| {
            let Some(eq) = (a..b).find(|&k| clean[k] == '=' && clean.get(k + 1) != Some(&'=') && !matches!(clean[k - 1], '=' | '!' | '<' | '>')) else { return false };
            if holds(a, eq) {
                return false;
            }
            let Some(rhs) = (eq + 1..b).find(|&k| !clean[k].is_whitespace()) else { return false };
            mine.iter().any(|x| x.start == rhs && field.match_at(&clean[x.end..b], 0).is_some())
        };
        for &list in &lists {
            let ids = arena.lists[list].clone();
            // only braced blocks (the root list, a `{ }` part) take a declaration and a new statement
            let braced = list == root
                || arena.sts.iter().any(|st| {
                    [&st.then, &st.other, &st.body].into_iter().flatten().any(|p| p.list == list && p.block)
                });
            if !braced || ids.is_empty() {
                continue;
            }
            let Some(last) = ids.iter().rev().find(|&&x| holds(arena.sts[x].start, arena.sts[x].end)).copied() else { continue };
            let region_end = arena.sts[last].end;
            let run_end = trailing_run(&arena, list, &copies).filter(|&r| r <= region_end);
            // the declaration goes after the block's leading declarations
            let decls = ids.iter().take_while(|&&x| arena.sts[x].kind == "simple" && is_decl(&clean[arena.sts[x].start..arena.sts[x].end])).count();
            for &stmt in ids.iter().skip(decls) {
                let st = &arena.sts[stmt];
                if st.start > arena.sts[last].start || !holds(st.start, st.end) {
                    continue;
                }
                if arena.walked(&[stmt]).iter().any(|&(x, _)| arena.sts[x].kind == "label" || arena.sts[x].kind == "case") {
                    continue;
                }
                for stop in [run_end, Some(region_end)] {
                    let Some(stop) = stop else { continue };
                    let chosen: Vec<&&Access> = mine.iter().filter(|x| x.start >= st.start && x.end <= stop).collect();
                    if chosen.len() < 2 || assigned(&clean[st.start..stop], index) {
                        continue;
                    }
                    let off = fresh(clean, "off");
                    let view = cs(&format!("(*({ty} *)((char *)({array}) + {off}))"));
                    let mut edits: Vec<Edit> = chosen.iter().map(|x| (x.start, x.end, view.clone())).collect();
                    let indent = s(&indent_of(source, st.start));
                    let set = format!("{off} = {index} * (s32)sizeof({ty});\n{indent}");
                    let declaration = format!("s32 {off};\n{indent}");
                    // C89: the declaration after the block's leading declarations, or ahead of its first statement
                    let decl_at = if decls > 0 {
                        let after = arena.sts[ids[decls - 1]].end;
                        let d_indent = s(&indent_of(source, arena.sts[ids[decls - 1]].start));
                        Some((after, format!("\n{d_indent}s32 {off};")))
                    } else if ids[0] != stmt {
                        let first = arena.sts[ids[0]].start;
                        Some((first, format!("s32 {off};\n{}", s(&indent_of(source, first)))))
                    } else {
                        None
                    };
                    match decl_at {
                        Some((at, text)) => {
                            edits.push((at, at, cs(&text)));
                            edits.push((st.start, st.start, cs(&set)));
                        }
                        None => edits.push((st.start, st.start, cs(&format!("{declaration}{set}")))),
                    }
                    out.push(edit(source, &edits));
                }
            }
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
        "record_offset_view_run.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = concat!(
        "typedef struct { s16 n; s16 active; s32 speed; s16 vx, vy, len; s32 d[3]; } Rope;\n",
        "extern Rope D_801D2370[];\n",
        "extern s32 D_801E19C4;\n",
        "s32 g(s32);\n",
        "#define R D_801D2370[i]\n",
        "\n",
        "void f(s32 i, s32 *out) {\n",
        "    s32 t;\n",
        "\n",
        "    t = i & 3;\n",
        "    out[0] = R.speed * t;\n",
        "    if (R.active > 0) {\n",
        "        R.vx = R.vx * 255 / 256 + (R.d[0] >> 9);\n",
        "        R.vy += ((g(SQ(R.len) - SQ(R.d[0] / 64)) << 6) - R.vy) >> 3;\n",
        "        D_801E19C4 = R.vx;\n",
        "    }\n",
        "}\n",
    );

    fn children() -> Vec<String> {
        variants(&cs(SRC), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    #[test]
    fn reads_the_run_through_one_byte_offset_and_leaves_the_closing_copy() {
        let kids = children();
        let view = "(*(Rope *)((char *)(D_801D2370) + off))";
        let want = kids.iter().find(|t| t.contains("    s32 t;\n    s32 off;\n") && t.contains("    off = i * (s32)sizeof(Rope);\n    out[0] = "))
            .unwrap_or_else(|| panic!("{kids:#?}"));
        assert!(want.contains(&format!("out[0] = {view}.speed * t;")), "{want}");
        assert!(want.contains(&format!("if ({view}.active > 0)")), "{want}");
        assert!(want.contains(&format!("{view}.vy += ((g(SQ({view}.len) - SQ({view}.d[0] / 64)) << 6) - {view}.vy) >> 3;")), "{want}");
        assert!(want.contains("        D_801E19C4 = R.vx;\n"), "{want}");
        // and the run through the closing copy too
        assert!(kids.iter().any(|t| t.contains(&format!("D_801E19C4 = {view}.vx;")) && t.contains("off = i * (s32)sizeof(Rope);\n    out[0]")), "{kids:#?}");
    }

    #[test]
    fn writes_direct_subscripts_too() {
        let direct = SRC.replace("#define R D_801D2370[i]\n", "").replace("R.", "D_801D2370[i].");
        let kids: Vec<String> = variants(&cs(&direct), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect();
        assert!(kids.iter().any(|t| t.contains("(*(Rope *)((char *)(D_801D2370) + off)).speed * t") && t.contains("D_801E19C4 = D_801D2370[i].vx;")), "{kids:#?}");
    }

    #[test]
    fn leaves_an_index_the_run_assigns_or_a_scalar_array() {
        let assigns = SRC.replace("        D_801E19C4 = R.vx;\n", "        i++;\n        D_801E19C4 = R.vx;\n");
        let kids: Vec<String> = variants(&cs(&assigns), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect();
        assert!(kids.iter().all(|t| !t.contains("i++;\n        D_801E19C4 = (*(Rope")), "{kids:#?}");
        let scalar = "extern s32 D_80001000[];\nvoid f(s32 i) {\n    D_80001000[i] = D_80001000[i] + D_80001000[i];\n}\n";
        assert!(variants(&cs(scalar), &cs("f")).is_empty());
    }
}

