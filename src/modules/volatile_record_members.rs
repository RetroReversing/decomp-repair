//! Rust-only repair: every scalar member of a record volatile, pointer members plain.
//!
//! The target reloads a member and narrows it in registers (`lhu; sll; sra`) where a plain read becomes `lh`. An N64 sound
//! starter: 1450 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "volatile_record_members",
    families: &["volatile_record_members"],
    needs: &["source", "name", "asm"],
    order: 207,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "volatile_record_members";

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if !asm.iter().collect::<String>().contains("lhu") {
        return vec![];
    }
    let head = &part.clean[..part.opening];
    let mut out: Vec<(Text, Text)> = vec![];
    for r in re_m(r"^(?:typedef )?struct[^\n{;]*\{[ \t]*\n((?:[ \t][^\n]*\n)+?)\}").find_all(head) {
        let member = re_m(r"^[ \t]+(?=(?:s8|u8|s16|u16|s32|u32|f32|int|char|short|long|float) [A-Za-z_]\w*(?:\[[^\]\n]*\])?;)");
        let found = member.find_all(&head[r[2].unwrap()..r[3].unwrap()]);
        if found.len() < 2 {
            continue;
        }
        let mut child = source.to_vec();
        for m in found.iter().rev() {
            let at = r[2].unwrap() + m[1].unwrap();
            child.splice(at..at, "volatile ".chars());
        }
        out.push((cs(FAMILY), child));
    }
    out.truncate(6);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_record_members.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalars_turn_volatile() {
        let out = variants(&cs("typedef struct {\n    s32 a;\n    void *p;\n    s16 b;\n} R;\nvoid f(void) {\n}\n"), &cs("f"), &cs("lhu $v0, 0($a0)\n"));
        assert_eq!(out[0].1.iter().collect::<String>(), "typedef struct {\n    volatile s32 a;\n    void *p;\n    volatile s16 b;\n} R;\nvoid f(void) {\n}\n");
    }
}
