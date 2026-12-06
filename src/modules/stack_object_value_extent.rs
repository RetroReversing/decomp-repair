//! Rust-only repair: an address-taken stack scalar that is also read or written as a value, sized to the room the
//! target's frame gives it.
//!
//! `stack_object_extent` (stack_extent_repairs) grows an m2c `spNN` local to the gap up to the next stack mark of the
//! target, but only when every use takes its address (or the local is a byte type), and only when the declaration has
//! a space between the type and the name. A pointer local such as `void *sp10;` that a call fills through `&sp10` and
//! the function also assigns (`sp10 = base + count * 0x40;`) is neither, so the family never fired: the draft kept a
//! 4-byte slot where the target reserves 16, the frame came out 8 bytes short and every saved register and stack offset
//! after it was wrong (a 59-instruction resource loader of an N64 game: 190 -> 75 once the slot was `void *sp10[4];`,
//! then exact after two other edits the library already makes).
//!
//! The declaration becomes an array of the room's size, `&spNN` is written as the array's name and every value use
//! as `spNN[0]`. Locals the existing family already handles (every use an address, or a byte type) are left to it.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m};
use super::stack_extent_repairs::{int0, size_of, stack_marks};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stack_object_value_extent",
    families: &["stack_object_value_extent"],
    needs: &["source", "name", "asm"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stack_object_value_extent";
const LIMIT: usize = 4;
type S = Vec<char>;

fn amp_before(t: &[char]) -> bool {
    re(r"(?:^|[^&])&\s*$").search(t, 0).is_some()
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(S, S)> {
    let Some(span) = find(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let hi = span.1.min(clean.len());
    let Some(opening) = clean[span.0.min(hi)..hi].iter().position(|&c| c == '{').map(|p| p + span.0) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let Some(marks) = stack_marks(asm) else { return vec![] };
    let declaration = re_m(r"^([ \t]*)([A-Za-z_]\w*(?:[ \t]+\*?|[ \t]*\*)[ \t]*)(sp([0-9A-Fa-f]+))[ \t]*;[ \t]*\n");
    let follow = re(r"\s*(?:\.|\[|->|\()");
    let mut result: Vec<(S, S)> = vec![];
    for hit in finditer(&declaration, &clean, opening, end) {
        let g = |k: usize| clean[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()].to_vec();
        let (kind_text, var, off_text) = (g(2), g(3), g(4));
        if off_text.len() > 30 {
            continue;
        }
        let Ok(offset) = i128::from_str_radix(&off_text.iter().collect::<String>(), 16) else { continue };
        let kind: String = kind_text.iter().collect::<String>().trim().to_string();
        let size = if kind.ends_with('*') { Some(4) } else { size_of(&kind) };
        let Some(size) = size else { continue };
        if matches!(kind.as_str(), "s8" | "u8" | "char") {
            continue; // the existing family sizes bytes
        }
        let hend = hit[1].unwrap();
        let var_s: String = var.iter().collect();
        let tail = &clean[hend..end];
        let uses = finditer(&re(&format!(r"\b{var_s}\b")), tail, 0, usize::MAX);
        let taken: Vec<bool> = uses.iter().map(|m| amp_before(&clean[..hend + m[0].unwrap()])).collect();
        // Only the case the existing family refuses: some address is taken and some use is a value.
        if !taken.iter().any(|&x| x) || taken.iter().all(|&x| x) {
            continue;
        }
        let values: Vec<&Vec<Option<usize>>> = uses.iter().zip(&taken).filter(|(_, &t)| !t).map(|(m, _)| m).collect();
        if values.iter().any(|m| follow.match_at(&clean[hend + m[1].unwrap()..], 0).is_some()) {
            continue;
        }
        let Some(&later) = marks.iter().find(|&&m| m > offset) else { continue };
        let extent = later - offset;
        if extent <= size || extent > 0x400 || extent % size != 0 {
            continue;
        }
        let mut body: S = source[hend..end].to_vec();
        for m in values.iter().rev() {
            let at = m[1].unwrap();
            body.splice(at..at, cs("[0]"));
        }
        body = super::csource::sub(&re(&format!(r"&\s*\b{var_s}\b")), &body, &var);
        let mut text: S = source[..hit[0].unwrap()].to_vec();
        text.extend(g(1));
        text.extend(kind_text.iter().copied());
        text.extend(cs(&format!("{var_s}[{}];\n", extent / size)));
        text.extend(&body);
        text.extend_from_slice(&source[end..]);
        if !result.iter().any(|(_, t)| *t == text) {
            result.push((cs(FAMILY), text));
        }
    }
    let _ = int0;
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_object_value_extent.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "glabel f\naddiu $sp, $sp, -0x40\nsw $ra, 0x3c($sp)\nsw $s0, 0x20($sp)\nsw $v0, 0x10($sp)\njal g\naddiu $a2, $sp, 0x10\n";
    const SRC: &str = "s32 f(u32 *a, void *b, u32 **c) {\n    void *sp10;\n    s32 n;\n\n    sp10 = (u8 *)a + 4;\n    g(a, 1, &sp10);\n    return 1;\n}\n";

    #[test]
    fn widens_a_pointer_scalar_used_as_value_and_address() {
        let out = variants(&cs(SRC), &cs("f"), &cs(ASM));
        assert_eq!(out.len(), 1);
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("void *sp10[4];"), "{text}");
        assert!(text.contains("sp10[0] = (u8 *)a + 4;"), "{text}");
        assert!(text.contains("g(a, 1, sp10);"), "{text}");
    }

    #[test]
    fn leaves_address_only_locals_to_the_existing_family() {
        let src = "void f(void) {\n    void *sp10;\n    g(&sp10);\n}\n";
        assert!(variants(&cs(src), &cs("f"), &cs(ASM)).is_empty());
    }

    #[test]
    fn needs_room_in_the_frame() {
        let asm = "glabel f\naddiu $sp, $sp, -0x18\nsw $ra, 0x14($sp)\nsw $v0, 0x10($sp)\n";
        assert!(variants(&cs(SRC), &cs("f"), &cs(asm)).is_empty());
    }
}
