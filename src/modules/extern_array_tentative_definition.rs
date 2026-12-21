//! A sized `extern` array global that the function indexes (and writes or reads
//! at multiple elements), defined in the unit instead:
//! `extern f32 D_80347DA0[255];` becomes the tentative definition
//! `f32 D_80347DA0[255];`.
//!
//! m2c declares every global array it sees as `extern`. Under IDO 7.1 `-O2`, a
//! 164-instruction N64 setup function (`func_802931D0`) fills and normalises a
//! 255-float table `D_80347DA0[255]`; uopt unrolls the normalisation loop by 4
//! and peels the first 3 iterations (`[0]`, `[1]`, `[2]`). With `extern f32
//! D_80347DA0[255];`, `as1` emitted an extra `lui $at, %hi(D_80347DA4)` before
//! loading `[1]` and could not hoist that load across the stores to `[0]`
//! (score 370). Dropping `extern` to the tentative definition
//! `f32 D_80347DA0[255];` (no other change) eliminated the extra `lui $at` and
//! hoisted `lwc1 $f18, %lo(D_80347DA4)($at)` before `div.s`, matching byte for
//! byte (370 -> 0).
//!
//! Hypothesis (not confirmed in IDO source, which is proprietary): `as1` gives a
//! TU-defined `.bss`/`.comm` array 8-byte alignment and therefore knows that
//! `+0` and `+4` cannot cross a 64 KiB `%hi` boundary, reusing `$at` for `+4`
//! while still reloading `$at` for `+8`. `extern_record_tentative_definition`
//! covers the same effect for complete struct/union globals; this family covers
//! sized array globals.
//!
//! The child drops `extern` from the declaration, nothing else; it is offered
//! only when the array has explicit bounds (never unsized `[]`), one declarator
//! and no initializer, and the function body subscripts it (either at least one
//! store through a subscript, or at least two distinct subscript expressions).

use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{escape, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "extern_array_tentative_definition",
    families: &["extern_array_tentative_definition"],
    needs: &["source", "name"],
    order: 185,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 4;

fn esc(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    escape(&c).iter().collect()
}

fn has_explicit_bounds(bounds: &str) -> bool {
    let mut any = false;
    let mut rest = bounds;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let Some(close) = after.find(']') else {
            return false;
        };
        if after[..close].trim().is_empty() {
            return false;
        }
        any = true;
        rest = &after[close + 1..];
    }
    any
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_start = part.opening + 1;
    let body_end = part.end.saturating_sub(1).max(body_start);
    let decl = re_m(
        r"^[ \t]*(extern[ \t]+)(?:(?:unsigned|signed|const|volatile|struct|union)[ \t]+)*[A-Za-z_]\w*(?:[ \t]*\*)*[ \t]+([A-Za-z_]\w*)[ \t]*(\[[^\]\n]+\](?:[ \t]*\[[^\]\n]+\])*)[ \t]*;",
    );
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for m in finditer(&decl, clean, 0, part.opening) {
        let (Some(es), Some(ee)) = (m[2], m[3]) else {
            continue;
        };
        let sym: String = group(clean, &m, 2).iter().collect();
        let bounds: String = group(clean, &m, 3).iter().collect();
        if !seen.insert(sym.clone()) || !has_explicit_bounds(&bounds) {
            continue;
        }
        let sub = re(&format!(r"\b{}\s*\[([^\]]+)\]", esc(&sym)));
        let store = re(&format!(
            r"\b{}\s*\[[^\]]+\](?:\s*\[[^\]]+\])*(?:\s*\.\s*[A-Za-z_]\w*)*\s*(?:[+\-*/%&|^]|<<|>>)?=[^=]",
            esc(&sym)
        ));
        let subs: BTreeSet<String> = finditer(&sub, clean, body_start, body_end)
            .iter()
            .map(|m| group(clean, m, 1).iter().collect::<String>().trim().to_string())
            .collect();
        let has_store = !finditer(&store, clean, body_start, body_end).is_empty();
        if !has_store && subs.len() < 2 {
            continue;
        }
        cuts.push((es, ee));
        if cuts.len() == LIMIT {
            break;
        }
    }
    let family: Vec<char> = "extern_array_tentative_definition".chars().collect();
    let apply = |chosen: &[(usize, usize)]| -> Vec<char> {
        let mut out = source.to_vec();
        for &(s, e) in chosen.iter().rev() {
            out.drain(s..e);
        }
        out
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> =
        cuts.iter().map(|c| (family.clone(), apply(&[*c]))).collect();
    if cuts.len() > 1 {
        out.push((family.clone(), apply(&cuts)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "extern_array_tentative_definition.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::cs;

    const TABLE_INIT: &str = "\
extern s32 D_8032392C;
extern f32 D_8033F480;
extern f32 D_80347DA0[255];

s32 func_802931D0(void *arg0) {
    s32 i;
    for (i = 0; i < 255; i++) {
        D_80347DA0[i] = D_80347DA0[i] / D_80347DA0[254];
        D_80347DA0[i] = D_80347DA0[i] * 255.0f;
    }
    return 1;
}
";

    #[test]
    fn defines_indexed_extern_array_in_the_unit() {
        // IDO 7.1 -O2 peeled 4x unrolled loop: 370 with extern array, 0 defined.
        let out = variants(&cs(TABLE_INIT), &cs("func_802931D0"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, cs("extern_array_tentative_definition"));
        let txt: String = out[0].1.iter().collect();
        assert_eq!(
            txt,
            TABLE_INIT.replace("extern f32 D_80347DA0[255];", "f32 D_80347DA0[255];")
        );
        // Scalar externs stay external.
        assert!(txt.contains("extern s32 D_8032392C;"));
        assert!(txt.contains("extern f32 D_8033F480;"));
    }

    #[test]
    fn handles_2d_and_qualified_arrays() {
        let src = "\
extern unsigned short A[16];
extern struct Pair B[4][2];
s32 f(s32 i) {
    A[i] = 1;
    return B[0][0].x + B[1][0].x;
}
";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out.len(), 3);
        let all: String = out[2].1.iter().collect();
        assert!(!all.contains("extern"));
        assert!(all.contains("unsigned short A[16];"));
        assert!(all.contains("struct Pair B[4][2];"));
    }

    #[test]
    fn skips_unsized_unused_and_scalar_externs() {
        let src = "\
extern f32 Unsized[];
extern f32 Unused[10];
extern f32 SingleRead[10];
extern s32 Scalar;
f32 f(void) {
    Scalar = 1;
    Unsized[0] = 1.0f;
    return SingleRead[0];
}
";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
