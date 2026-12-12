//! Rust-only repair: copies out of an array of records (`out = A[i].f;`) read through the member's address
//! (`out = *&A[i].f;`), two of a run at a time or all of them.
//!
//! ```text
//! D_801E19C4 = D_801D2370[i].vx;           D_801E19C4 = *&D_801D2370[i].vx;
//! D_801E19C8 = D_801D2370[i].vy;     ->    D_801E19C8 = *&D_801D2370[i].vy;
//! D_801E19CC = D_801D2370[i].vz;           D_801E19CC = D_801D2370[i].vz;
//! ```
//!
//! The code is the same instruction for instruction; what changes is the frame. A member read of an array element is
//! expanded as one address (`symbol + index * size` with the member folded into the constant), but a read through the
//! member's address is expanded as an address sum first. Two such straight-line reads of one symbol share the symbol's
//! register after cse, combine folds the first read's sum into its `mem` while the symbol's set is kept for the second,
//! and the dead sum keeps its reference count: no register class, so reload's `alter_reg` gives it an 8-byte stack slot
//! nothing reads, after every spilled pseudo created before it (the mechanism of
//! docs/learnings/finding/byte-arithmetic-table-reads-leave-a-frame-hole.md in decompdecomp; combine's part is a
//! hypothesis from its source). So a frame 8 bytes smaller than the target's whose spill slots are all right but the
//! last (the slot sits above the argument spills, where no `volatile` pad can go) needs one more of these.
//! On a 565-instruction N64 rope update (SN GCC 2.7.2 `-G0 -mips3 -O2`) the frame was the only difference left (24):
//! the velocity copies after the update with the first two read `*&D_801D2370[i].vx`, `*&...vy` gave 0; one alone, or
//! all three, left it (24 and 829). `*(s16 *)&...`, `((s16 *)&...)[0]` and `*(s16 *)((u8 *)D + i * 0x344 + 0xC)` gave
//! the same 0.
//!
//! Offered for each run of at least two consecutive simple statements `dst = BASE.member;`, where BASE is an indexed
//! array (`A[i]`) or an object-like macro defined as one; each pair of the run first (in order), then the whole run,
//! then the same children with any unread `volatile` scalar local removed (a frame pad an earlier search added: from
//! the saved best at 8, with the pad, the reads alone gave 32 and with the pad removed 0).

use super::goto_structure_repairs::Arena;
use super::integer_repair_support::{edit, view_with_defines, IDENT};
use super::pattern_repairs::{re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "copy_run_field_address_read",
    families: &["copy_run_field_address_read"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

const FAMILY: &str = "copy_run_field_address_read";
const LIMIT: usize = 16;
const MAX_RUN: usize = 8;

type Text = Vec<char>;

/// Object-like macros whose body is one indexed array element (`#define R D_801D2370[i]`).
fn element_macros(source: &[char]) -> Vec<String> {
    let m = re(&format!(r"(?m)^[ \t]*#[ \t]*define[ \t]+({IDENT})[ \t]+\(?[ \t]*{IDENT}[ \t]*\[[^\]\n]+\][ \t]*\)?[ \t]*$"));
    m.find_all(source).into_iter().map(|g| source[g[2].unwrap()..g[3].unwrap()].iter().collect()).collect()
}

/// For a copy statement, the position in `text` where its record read (`BASE.member`) starts.
fn read_start(text: &[char], macros: &[String]) -> Option<usize> {
    let copy = re(&format!(
        r"^\s*[^;=]*[^;=!<>+\-*/%&|^]\s*=\s*((?:{IDENT}\s*\[[^\];=]+\]|{IDENT})\s*\.\s*{IDENT})\s*;\s*$"
    ));
    let m = copy.match_at(text, 0)?;
    let (a, b) = (m[2].unwrap(), m[3].unwrap());
    let read = &text[a..b];
    if read.contains(&'[') {
        return Some(a);
    }
    let base: String = read.iter().take_while(|c| c.is_alphanumeric() || **c == '_').collect();
    macros.iter().any(|n| *n == base).then_some(a)
}

/// The lines declaring an unread `volatile` scalar local (`volatile s32 s;`, a frame pad an earlier search left):
/// the slot these reads add is the one such a pad stood in for, from below the spills, so each child is also offered
/// with the pads removed.
fn unread_volatile_pads(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<Edit> {
    let decl = re(&format!(r"(?m)^[ \t]*volatile[ \t]+(?:unsigned[ \t]+|signed[ \t]+)?{IDENT}[ \t]+({IDENT})[ \t]*;[ \t]*\n"));
    let mut out = vec![];
    for m in decl.find_all(&clean[lo..hi]) {
        let (a, b) = (lo + m[0].unwrap(), lo + m[1].unwrap());
        let name: String = clean[lo + m[2].unwrap()..lo + m[3].unwrap()].iter().collect();
        if re(&format!(r"\b{name}\b")).find_all(source).len() == 1 {
            out.push((a, b, vec![]));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, _defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(closing) = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    let mut arena = Arena::empty();
    let Ok(root) = arena.parse(clean, part.opening + 1, closing) else { return vec![] };
    let mut lists = vec![];
    arena.blocks(root, &mut lists);
    let macros = element_macros(source);
    let pads = unread_volatile_pads(source, clean, part.opening, closing);
    let mut out: Vec<Text> = vec![];
    let mut padless: Vec<Text> = vec![];
    for &list in &lists {
        let ids = arena.lists[list].clone();
        let mut runs: Vec<Vec<usize>> = vec![];
        let mut run: Vec<usize> = vec![];
        for &x in &ids {
            let st = &arena.sts[x];
            let hit = if st.kind == "simple" { read_start(&clean[st.start..st.end], &macros) } else { None };
            match hit {
                Some(a) => run.push(st.start + a),
                None => {
                    if run.len() >= 2 {
                        runs.push(std::mem::take(&mut run));
                    }
                    run.clear();
                }
            }
        }
        if run.len() >= 2 {
            runs.push(run);
        }
        for run in runs {
            let run: Vec<usize> = run.into_iter().take(MAX_RUN).collect();
            let mut picks: Vec<Vec<usize>> = vec![];
            for a in 0..run.len() {
                for b in a + 1..run.len() {
                    picks.push(vec![run[a], run[b]]);
                }
            }
            if run.len() > 2 {
                picks.push(run.clone());
            }
            for pick in picks {
                let edits: Vec<Edit> = pick.iter().map(|&at| (at, at, cs("*&"))).collect();
                out.push(edit(source, &edits));
                if !pads.is_empty() {
                    let mut both = edits.clone();
                    both.extend(pads.iter().cloned());
                    padless.push(edit(source, &both));
                }
            }
        }
    }
    out.extend(padless);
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
        "copy_run_field_address_read.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "#define R D_801D2370[i]\nvoid f(s32 i) {\n    if (R.active > 0) {\n        g(i);\n        D_801E19C4 = R.vx;\n        D_801E19C8 = R.vy;\n        D_801E19CC = D_801D2370[i].vz;\n    }\n}\n";

    #[test]
    fn reads_two_copies_of_the_run_through_the_member_address() {
        let k = kids(SRC);
        assert!(k[0].contains("        D_801E19C4 = *&R.vx;\n        D_801E19C8 = *&R.vy;\n        D_801E19CC = D_801D2370[i].vz;\n"), "{k:#?}");
        assert!(k.iter().any(|t| t.contains("D_801E19C4 = R.vx;\n        D_801E19C8 = *&R.vy;\n        D_801E19CC = *&D_801D2370[i].vz;\n")), "{k:#?}");
        assert!(k.iter().any(|t| t.contains("*&R.vx;\n        D_801E19C8 = *&R.vy;\n        D_801E19CC = *&D_801D2370[i].vz;\n")), "{k:#?}");
        assert_eq!(k.len(), 4, "{k:#?}");
        // an unread volatile pad is dropped in a second child of each
        let padded = SRC.replace("void f(s32 i) {\n", "void f(s32 i) {\n    volatile s32 s;\n");
        let k = kids(&padded);
        assert_eq!(k.len(), 8, "{k:#?}");
        assert!(k[0].contains("volatile s32 s;") && k[0].contains("*&R.vx;\n        D_801E19C8 = *&R.vy;"), "{k:#?}");
        assert!(k[4].starts_with("#define R D_801D2370[i]\nvoid f(s32 i) {\n    if (R.active > 0)") && k[4].contains("*&R.vx;\n        D_801E19C8 = *&R.vy;"), "{k:#?}");
        // the test's read of R.active is not a copy
        assert!(k.iter().all(|t| t.contains("if (R.active > 0)")));
    }

    #[test]
    fn leaves_single_copies_compound_updates_and_plain_names() {
        let one = "void f(s32 i) {\n    D_801E19C4 = D_801D2370[i].vx;\n    g(i);\n    D_801E19C8 = D_801D2370[i].vy;\n}\n";
        assert!(kids(one).is_empty());
        let compound = "void f(s32 i) {\n    a += D_801D2370[i].vx;\n    b -= D_801D2370[i].vy;\n}\n";
        assert!(kids(compound).is_empty());
        let plain = "void f(s32 i) {\n    a = s.vx;\n    b = s.vy;\n}\n";
        assert!(kids(plain).is_empty());
    }
}
