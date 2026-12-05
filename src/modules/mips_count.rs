//! mips_count.py: a fixed CP0 Count read.
use super::mips_compare::leaf_words;
use super::cs;

pub const HEADER: &str = "#ifndef DECOMP_MIPS_READ_COUNT\n#define DECOMP_MIPS_READ_COUNT\n#define __builtin_mips_read_count() ({ unsigned int __decomp_count; __asm__ volatile(\"mfc0 %0,$9\" : \"=r\"(__decomp_count) : : \"memory\"); __decomp_count; })\n#endif\n";

pub fn header() -> Vec<char> {
    cs(HEADER)
}

/// `Some(None)`: Python None; outer `None`: left to the Python (a pc over 128 bits).
pub fn candidate(asm: &[char], name: &[char], registered: bool) -> Option<Option<Vec<char>>> {
    let words = match leaf_words(asm, name, registered, 3)? {
        Some(w) => w,
        None => return Some(None),
    };
    if words != [0x40024800, 0x03e00008, 0] {
        return Some(None);
    }
    let mut out = cs("unsigned int ");
    out.extend_from_slice(name);
    out.extend(cs("(void) { return __builtin_mips_read_count(); }\n"));
    Some(Some(out))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_count.header" => Some(s(&header())),
        "mips_count.candidate" => {
            Some(candidate(&text(a[0]), &text(a[1]), boolean(a[2])).map_or("ni".into(), |r| opt(r, |v| s(&v))))
        }
        _ => None,
    }
}
