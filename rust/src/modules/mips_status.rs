//! mips_status.py: a fixed CP0 Status read.
use super::mips_compare::leaf_words;
use super::cs;

pub const HEADER: &str = "#ifndef DECOMP_MIPS_READ_STATUS\n#define DECOMP_MIPS_READ_STATUS\n#define __builtin_mips_read_status() ({ unsigned int __decomp_status; __asm__ volatile(\"mfc0 %0,$12\" : \"=r\"(__decomp_status) : : \"memory\"); __decomp_status; })\n#endif\n";

pub fn header() -> Vec<char> {
    cs(HEADER)
}

/// `Some(None)`: Python None; outer `None`: left to the Python (a pc over 128 bits).
pub fn candidate(asm: &[char], name: &[char], registered: bool) -> Option<Option<Vec<char>>> {
    let words = match leaf_words(asm, name, registered, 3)? {
        Some(w) => w,
        None => return Some(None),
    };
    if words != [0x40026000, 0x03e00008, 0] {
        return Some(None);
    }
    let mut out = cs("unsigned int ");
    out.extend_from_slice(name);
    out.extend(cs("(void) { return __builtin_mips_read_status(); }\n"));
    Some(Some(out))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_status.header" => Some(s(&header())),
        "mips_status.candidate" => {
            Some(candidate(&text(a[0]), &text(a[1]), boolean(a[2])).map_or("ni".into(), |r| opt(r, |v| s(&v))))
        }
        _ => None,
    }
}
