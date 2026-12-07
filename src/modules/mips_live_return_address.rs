//! mips_live_return_address.py: fixed current link-register snapshots for a registered 32-bit GNU MIPS compiler.
//! Hub API: `header()` and `stores(asm, after_call)`.
use super::mips_addresses::resolved;
use super::{cs, rx};
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

/// `header()`: the C header that defines `__builtin_mips_live_return_address()`.
pub const HEADER: &str = "#ifndef DECOMP_MIPS_LIVE_RETURN_ADDRESS\n#define DECOMP_MIPS_LIVE_RETURN_ADDRESS\n#define __builtin_mips_live_return_address() ({ register void *decomp_live_ra __asm__(\"$31\"); __asm__ volatile(\"\" : \"=r\"(decomp_live_ra) : : \"memory\"); decomp_live_ra; })\n#endif\n";

pub fn header() -> Vec<char> {
    cs(HEADER)
}

fn re_word() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| rx(&[&cs(r"/\*\s*[0-9A-Fa-f]+\s+([0-9A-Fa-f]+)\s+([0-9A-Fa-f]{8})\s*\*/")], 0))
}

/// `stores(asm, *, after_call=False)`: the sorted absolute addresses of proven word stores of `$ra` (not frame saves) in the
/// contiguous encoded runs of a spimdisasm listing; with `after_call`, only stores after a call that no later `$ra`
/// assignment undoes. `None`: a program counter wider than 128 bits (keep the Python).
pub fn stores(asm: &[char], after_call: bool) -> Option<Vec<i64>> {
    let mut chunks: Vec<Vec<u8>> = vec![];
    let mut chunk: Vec<u8> = vec![];
    let mut previous: Option<u128> = None;
    for m in re_word().find_all(asm) {
        let pc_text: String = asm[m[2].unwrap()..m[3].unwrap()].iter().collect();
        let trimmed = pc_text.trim_start_matches('0');
        if trimmed.len() > 31 {
            return None;
        }
        let pc = if trimmed.is_empty() { 0 } else { u128::from_str_radix(trimmed, 16).ok()? };
        if let Some(p) = previous {
            if pc != p + 4 {
                chunks.push(std::mem::take(&mut chunk));
            }
        }
        let w = u32::from_str_radix(&asm[m[4].unwrap()..m[5].unwrap()].iter().collect::<String>(), 16).ok()?;
        chunk.extend_from_slice(&w.to_be_bytes());
        previous = Some(pc);
    }
    chunks.push(chunk);
    let mut result: BTreeSet<i64> = BTreeSet::new();
    for code in &chunks {
        let addresses = resolved(code, true);
        let mut called = false;
        for offset in (0..code.len()).step_by(4) {
            let word = u32::from_be_bytes([code[offset], code[offset + 1], code[offset + 2], code[offset + 3]]);
            let op = word >> 26;
            let funct = word & 63;
            if op == 3 || (op == 0 && funct == 9 && (word >> 11) & 31 == 31) {
                called = true;
            } else if (op == 0 && (word >> 11) & 31 == 31 && funct != 8 && funct != 9)
                || (![0, 2, 3, 4, 5, 6, 7, 40, 41, 42, 43, 46, 47].contains(&op) && (word >> 16) & 31 == 31)
            {
                called = false;
            }
            if (called || !after_call) && op == 43 && (word >> 16) & 31 == 31 && (word >> 21) & 31 != 29 {
                if let Some(&(_, address)) = addresses.iter().find(|(o, _)| *o == offset) {
                    result.insert(address);
                }
            }
        }
    }
    Some(result.into_iter().collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_live_return_address.header" => Some(s(&header())),
        "mips_live_return_address.stores" => Some(stores(&text(a[0]), boolean(a[1])).map_or("ni".into(), |v| wire_set(&v, |x| x.to_string()))),
        _ => None,
    }
}
