//! Rust-only repair: add a table read that `combine` folds to zero to an assignment that already
//! reads that table, so GCC 2.7.2 leaves one or two more 8-byte stack slots and nothing else.
//!
//! ```text
//! a = (s16)((u16 *)sinTable)[(0x1400 - yaw) & 0xFFF] >> 2;
//! b = (s16)((u16 *)sinTable)[(0x1000 - yaw) & 0xFFF] >> 2;
//!                         ->
//! b = ((s16)((u16 *)sinTable)[(0x1000 - yaw) & 0xFFF] >> 2) + (((u16 *)sinTable)[0] & 0x10000);
//! ```
//!
//! Why (N64 SN GCC 2.7.2 `-G0 -mips3 -O2`, an actor script and motion routine of 1012 instructions,
//! 22 -> 0, the last difference was the frame alone: `addiu $sp, -0xa8` against `-0xb8` and every
//! saved register 0x10 lower). The extra read is `(zero_extend (mem:HI)) & 0x10000`, which cse keeps
//! and combine folds to 0 through `nonzero_bits`, deleting the read and its address. Until combine
//! reaches it, though, the table's symbol pseudo is still live after the statement's real lookups.
//! Each real lookup is then a three-insn combine (symbol set, address add, load) whose symbol set
//! has to survive, so combine keeps it as `newi2pat` and the address register's death note, with no
//! insn left to hang on, becomes a `(use (reg))` at the block label (combine.c `distribute_notes`).
//! That register keeps `reg_n_refs > 0` without a hard register, and reload's first `alter_reg`
//! pass gives it a stack slot after the real spill slots, so the frame grows by 8 bytes per lookup
//! and no instruction changes. A hypothesis for other compilers; measured on the SN and KMC builds
//! of GCC 2.7.2 only.
//!
//! One child per assignment whose right side reads a table through a cast (`((s16 *)T)[i]`,
//! `((u16 *)T)[i]`, bytes alike); where the statement already ends the table's last use in its
//! block, the pad adds slots, elsewhere it usually adds none or changes the code, which the judge
//! sorts out.
use super::aero_text::text;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "folded_lookup_frame_pad",
    families: &["folded_lookup_frame_pad"],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "folded_lookup_frame_pad";
const MAX_CHILDREN: usize = 16;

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
    // A plain assignment: `lhs = rhs;`, the right side free of statements and braces.
    let stmt = re_m(r"^[ \t]*[^;{}\n=]+?[ \t]=[ \t]+([^;{}]+?);");
    let table = re(
        r"\(\s*\(\s*(?:const\s+)?(?:s16|u16|s8|u8|short|unsigned\s+short|signed\s+char|unsigned\s+char|char)\s*\*\s*\)\s*([A-Za-z_]\w*)\s*\)\s*\[",
    );
    if text(clean, body_from, body_to).contains("& 0x10000)") {
        // Already padded once: the family adds one pad per candidate.
        return vec![];
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for m in finditer(&stmt, clean, body_from, body_to) {
        if out.len() >= MAX_CHILDREN {
            break;
        }
        let (rs, re_) = (m[2].unwrap(), m[3].unwrap());
        let Some(t) = finditer(&table, clean, rs, re_).into_iter().next() else {
            continue;
        };
        let sym = text(clean, t[2].unwrap(), t[3].unwrap());
        let pad = format!(") + (((u16 *){sym})[0] & 0x10000)");
        let cand = edit(source, &[(rs, rs, cs("(")), (re_, re_, cs(&pad))]);
        if cand != source && !out.iter().any(|(_, c)| *c == cand) {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "folded_lookup_frame_pad.variants" => {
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
    fn pads_each_table_lookup_assignment() {
        let src = "\
void f(s32 *o, u32 yaw) {
    s32 a;
    s32 b;
    a = (s16)((u16 *)sinTable)[(0x1400 - yaw) & 0xFFF] >> 2;
    b = (s16)((u16 *)sinTable)[(0x1000 - yaw) & 0xFFF] >> 2;
    o[1] = a * b;
}
";
        let got = run(src, "f");
        assert_eq!(got.len(), 2);
        assert!(got[1].contains(
            "    b = ((s16)((u16 *)sinTable)[(0x1000 - yaw) & 0xFFF] >> 2) + (((u16 *)sinTable)[0] & 0x10000);"
        ));
        assert!(got[1].contains("    a = (s16)((u16 *)sinTable)[(0x1400 - yaw) & 0xFFF] >> 2;"));
        assert!(got[0].contains("    a = ((s16)((u16 *)sinTable)[(0x1400 - yaw) & 0xFFF] >> 2) + (((u16 *)sinTable)[0] & 0x10000);"));
    }

    #[test]
    fn pads_field_stores_and_byte_tables() {
        let src = "\
void f(u8 *o, s32 i) {
    *(s32 *)(o + 4) = *(s32 *)(o + 8) + ((((s16 *)sinTable)[i & 0xFFF] * 3) >> 9);
    o[0] = ((u8 *)D_80001000)[i];
}
";
        let got = run(src, "f");
        assert_eq!(got.len(), 2);
        assert!(got[0].contains("+ (((u16 *)sinTable)[0] & 0x10000);"));
        assert!(got[1].contains("    o[0] = (((u8 *)D_80001000)[i]) + (((u16 *)D_80001000)[0] & 0x10000);"));
    }

    #[test]
    fn skips_assignments_without_table_reads_and_padded_sources() {
        let src = "\
void f(s32 *o, s32 *p) {
    s32 a;
    a = p[3];
    o[a] += 2;
    if (a == 4) {
        o[0] = a;
    }
}
";
        assert!(run(src, "f").is_empty());
        let padded = "\
void f(s32 *o, s32 i) {
    o[0] = (((s16 *)sinTable)[i]) + (((u16 *)sinTable)[0] & 0x10000);
    o[1] = ((s16 *)sinTable)[i + 1];
}
";
        assert!(run(padded, "f").is_empty());
    }
}
