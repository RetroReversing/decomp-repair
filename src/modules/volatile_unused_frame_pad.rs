//! Rust-only repair: qualify unused non-volatile scalar frame-padding locals (such as
//! `s32 __repair_unused_frame_0;` inserted by `inferred_frame_reservation`) with `volatile` so
//! `ido-7.1-ncc` (`edgcpfe`) retains their stack slot instead of dead-eliminating them.
//!
//! ```text
//! s32 f(void *arg0, s32 arg1, f32 arg2) {      s32 f(void *arg0, s32 arg1, f32 arg2) {
//!     s32 spC4;                                    s32 spC4;
//!     u8 sp80[0x44];                               u8 sp80[0x44];
//!     u8 sp40[0x40];                      ->       u8 sp40[0x40];
//!     s32 __repair_unused_frame_0;                 volatile s32 __repair_unused_frame_0;
//!     f32 temp_fv0;                                f32 temp_fv0;
//!     ...                                          ...
//! }                                            }
//! ```
//!
//! Why (N64 `ido-7.1-ncc -O2 -mips2 -G 0 -non_shared -Wab,-r4300_mul`, `func_802E9E44` in Aero
//! Fighters Assault, score 17 -> 0 under `ido-7.1-ncc`, 10 -> 0 from the `ido-7.1` saved best):
//! IDO 7.1's C frontend (`cfe`) reserves a stack slot for every declared local even when unused,
//! so `inferred_frame_reservation` emits plain `s32 __repair_unused_frame_0;`. When the same C is
//! compiled with IDO 7.1's C++ frontend (`ido-7.1-ncc` / `edgcpfe`) — needed when `cfe` swaps
//! `const * field` float multiply operands (`240.0f * *(f32 *)(arg0 + 0xC8)`) — `edgcpfe` drops
//! non-volatile unused scalars, shrinking the frame by 8 bytes (`-0xc0` vs `-0xc8`). Qualifying
//! the unused scalar with `volatile` keeps the slot and restores the exact stack layout.
use super::aero_text::text;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "volatile_unused_frame_pad",
    families: &["volatile_unused_frame_pad"],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "volatile_unused_frame_pad";

type Edit = (usize, usize, Vec<char>);

fn is_id(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn count_ident_occurrences(clean: &[char], name: &str, from: usize, to: usize) -> usize {
    let n: Vec<char> = name.chars().collect();
    if n.is_empty() {
        return 0;
    }
    let mut count = 0;
    let mut i = from;
    while i + n.len() <= to {
        if clean[i..i + n.len()] == n[..]
            && (i == 0 || !is_id(clean[i - 1]))
            && (i + n.len() >= clean.len() || !is_id(clean[i + n.len()]))
        {
            count += 1;
            i += n.len();
        } else {
            i += 1;
        }
    }
    count
}

struct UnusedDecl {
    type_start: usize,
    is_repair_frame: bool,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_from = part.opening + 1;
    let body_to = part.end.saturating_sub(1);
    if body_from >= body_to {
        return vec![];
    }

    let rx = re_m(
        r"^([ \t]*)((?:(?:unsigned|signed)[ \t]+)?(?:char|short|int|long|float|double|s8|u8|s16|u16|s32|u32|s64|u64|f32|f64))[ \t]+([A-Za-z_]\w*)[ \t]*;[ \t]*\n?",
    );

    let mut repair_decls = vec![];
    let mut other_decls = vec![];
    for m in finditer(&rx, clean, body_from, body_to) {
        let type_start = m[4].unwrap();
        let var_start = m[6].unwrap();
        let var_end = m[7].unwrap();
        let var = text(clean, var_start, var_end);
        if count_ident_occurrences(clean, &var, body_from, body_to) != 1 {
            continue;
        }
        let item = UnusedDecl {
            type_start,
            is_repair_frame: var.starts_with("__repair_unused_frame"),
        };
        if item.is_repair_frame {
            repair_decls.push(item);
        } else {
            other_decls.push(item);
        }
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let push_edits = |out: &mut Vec<(Vec<char>, Vec<char>)>, edits: Vec<Edit>| {
        if edits.is_empty() {
            return;
        }
        let cand = edit(source, &edits);
        if cand != source && !out.iter().any(|(_, c)| *c == cand) {
            out.push((cs(FAMILY), cand));
        }
    };

    if repair_decls.len() > 1 {
        let all: Vec<Edit> = repair_decls
            .iter()
            .map(|d| (d.type_start, d.type_start, cs("volatile ")))
            .collect();
        push_edits(&mut out, all);
    }

    for d in repair_decls.iter().chain(other_decls.iter()) {
        if out.len() >= 4 {
            break;
        }
        push_edits(&mut out, vec![(d.type_start, d.type_start, cs("volatile "))]);
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_unused_frame_pad.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, func: &str) -> Vec<String> {
        variants(&cs(src), &cs(func))
            .iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn qualifies_repair_unused_frame_local_for_ido_ncc() {
        let src = "\
s32 func_802E9E44(void *arg0, s32 arg1, f32 arg2) {
    s32 spC4;
    u8 sp80[0x44];
    u8 sp40[0x40];
    s32 __repair_unused_frame_0;
    f32 temp_fv0;

    spC4 = 1;
    temp_fv0 = arg2;
    return spC4;
}
";
        let got = run(src, "func_802E9E44");
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("    volatile s32 __repair_unused_frame_0;"));
        assert!(got[0].contains("    s32 spC4;"));
    }

    #[test]
    fn skips_already_volatile_and_used_locals() {
        let src = "\
s32 f(s32 a) {
    volatile s32 __repair_unused_frame_0;
    s32 used;
    used = a;
    return used;
}
";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn emits_combined_child_for_multiple_repair_frame_locals() {
        let src = "\
void f(void) {
    s32 __repair_unused_frame_0;
    s32 __repair_unused_frame_1;
    g();
}
";
        let got = run(src, "f");
        assert!(got.len() >= 1);
        assert!(got[0].contains("    volatile s32 __repair_unused_frame_0;"));
        assert!(got[0].contains("    volatile s32 __repair_unused_frame_1;"));
    }
}
