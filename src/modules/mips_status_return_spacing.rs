//! mips_status_return_spacing.py: a fixed standalone VR4300 Status write with return-branch spacing.
use super::mips_compare::leaf_words;
use super::cs;

pub const HEADER: &str = "#ifndef DECOMP_MIPS_WRITE_STATUS_RETURN_SPACING\n#define DECOMP_MIPS_WRITE_STATUS_RETURN_SPACING\n#define __builtin_mips_write_status_return_spacing(value) __asm__ volatile(\".set noreorder\\n\\tmtc0 %0,$12\\n\\tnop\\n\\t.set reorder\" : : \"r\"((unsigned int)(value)) : \"memory\")\n#endif\n";

pub fn header() -> Vec<char> {
    cs(HEADER)
}

/// `Some(None)`: Python None; outer `None`: left to the Python (a pc over 128 bits).
pub fn candidate(asm: &[char], name: &[char], registered: bool) -> Option<Option<Vec<char>>> {
    let words = match leaf_words(asm, name, registered, 4)? {
        Some(w) => w,
        None => return Some(None),
    };
    if words != [0x40846000, 0, 0x03e00008, 0] {
        return Some(None);
    }
    let mut out = cs("void ");
    out.extend_from_slice(name);
    out.extend(cs("(int value) { __builtin_mips_write_status_return_spacing(value); }\n"));
    Some(Some(out))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_status_return_spacing.header" => Some(s(&header())),
        "mips_status_return_spacing.candidate" => {
            Some(candidate(&text(a[0]), &text(a[1]), boolean(a[2])).map_or("ni".into(), |r| opt(r, |v| s(&v))))
        }
        _ => None,
    }
}
