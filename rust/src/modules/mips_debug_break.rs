//! mips_debug_break.py: a fixed MIPS debugger breakpoint (`BREAK 9`) for legacy GNU C toolchains, and the combined header of
//! the registered fixed GNU MIPS operations.
use super::{cs, rx};
use std::collections::HashSet;

fn break_header() -> Vec<char> {
    cs("#ifndef DECOMP_MIPS_DEBUG_BREAK\n#define DECOMP_MIPS_DEBUG_BREAK\n#define __builtin_mips_debug_break() __asm__ volatile(\"break 9\" : : : \"memory\")\n#endif\n")
}

/// `header()`: every fixed GNU MIPS operation's header, in the Python's order.
pub fn header() -> Vec<char> {
    let mut out = super::mips_status_return_spacing::header();
    out.extend(break_header());
    out.extend(super::mips_live_return_address::header());
    out.extend(super::mips_fcsr::header());
    out.extend(super::mips_count::header());
    out.extend(super::mips_status::header());
    out.extend(super::mips_compare::header());
    out
}

/// `header_for(source)`: only the headers whose intrinsic the source names.
pub fn header_for(source: &[char]) -> Vec<char> {
    let re = rx(&[&cs(r"[A-Za-z_]\w*")], 0);
    let used: HashSet<String> = re.find_all(source).iter().map(|m| source[m[0].unwrap()..m[1].unwrap()].iter().collect()).collect();
    let has = |n: &str| used.contains(n);
    let mut out = vec![];
    if has("__builtin_mips_write_status_return_spacing") { out.extend(super::mips_status_return_spacing::header()); }
    if has("__builtin_mips_debug_break") { out.extend(break_header()); }
    if has("__builtin_mips_live_return_address") { out.extend(super::mips_live_return_address::header()); }
    if has("__builtin_mips_exchange_fcsr") { out.extend(super::mips_fcsr::header()); }
    if has("__builtin_mips_read_count") { out.extend(super::mips_count::header()); }
    if has("__builtin_mips_read_status") { out.extend(super::mips_status::header()); }
    if has("__builtin_mips_write_compare") { out.extend(super::mips_compare::header()); }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_debug_break.header" => Some(s(&header())),
        "mips_debug_break.header_for" => Some(s(&header_for(&text(a[0])))),
        _ => None,
    }
}
