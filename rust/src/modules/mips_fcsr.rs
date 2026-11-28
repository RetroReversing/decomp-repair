//! mips_fcsr.py: a fixed floating-point control/status exchange for registered GNU MIPS compilers.
use super::mips_compare::leaf_words;
use super::cs;

pub const HEADER: &str = "#ifndef DECOMP_MIPS_FCSR_EXCHANGE\n#define DECOMP_MIPS_FCSR_EXCHANGE\n#define __builtin_mips_exchange_fcsr(value) ({ unsigned int __decomp_fcsr_old; unsigned int __decomp_fcsr_new = (value); __asm__ volatile(\"cfc1 %0,$31\\n\\tctc1 %1,$31\" : \"=&r\"(__decomp_fcsr_old) : \"r\"(__decomp_fcsr_new) : \"memory\"); __decomp_fcsr_old; })\n#endif\n";

pub fn header() -> Vec<char> {
    cs(HEADER)
}

/// `Some(None)`: Python None; outer `None`: left to the Python (a pc over 128 bits).
pub fn candidate(asm: &[char], name: &[char], registered: bool) -> Option<Option<Vec<char>>> {
    let words = match leaf_words(asm, name, registered, 4)? {
        Some(w) => w,
        None => return Some(None),
    };
    let (read, write, ret, slot) = (words[0], words[1], words[2], words[3]);
    let ok = read >> 26 == 17
        && (read >> 21) & 31 == 2
        && (read >> 16) & 31 == 2
        && (read >> 11) & 31 == 31
        && read & 2047 == 0
        && write >> 26 == 17
        && (write >> 21) & 31 == 6
        && (write >> 16) & 31 == 4
        && (write >> 11) & 31 == 31
        && write & 2047 == 0
        && ret == 0x03e00008
        && slot == 0;
    if !ok {
        return Some(None);
    }
    let mut out = cs("unsigned int ");
    out.extend_from_slice(name);
    out.extend(cs("(unsigned int value) { return __builtin_mips_exchange_fcsr(value); }\n"));
    Some(Some(out))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_fcsr.header" => Some(s(&header())),
        "mips_fcsr.candidate" => {
            Some(candidate(&text(a[0]), &text(a[1]), boolean(a[2])).map_or("ni".into(), |r| opt(r, |v| s(&v))))
        }
        _ => None,
    }
}
