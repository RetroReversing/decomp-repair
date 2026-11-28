//! Rust twins of the library's repair modules, one file per module, named as the Python module is. Each public function
//! answers what the Python function answers (tests/module_diff.py compares them); `None` means "arguments the Python
//! reads in its own way (negative slices...)": the caller keeps the Python.
// One line per ported module: `pub mod NAME;` here and `NAME` in `dispatch` below (keep both lists sorted).
pub mod call_evidence;
pub mod float_local_safety;
pub mod fmt;
pub mod later_local_phases;
pub mod lifetime_donor_ranking;
pub mod mips_hazards;
pub mod mips_literals;
pub mod mips_pointer_lifetime;
pub mod mips_tail_dispatch;
pub mod operand_focus;

/// `moddiff`'s entry: `name` is `module.function`, `args` the line's tab-separated arguments (see `fmt` for decoding).
/// `None`: not a ported function. A module's own `dispatch` answers `Some(answer)` for its functions.
pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    call_evidence::dispatch(name, args)
        .or_else(|| float_local_safety::dispatch(name, args))
        .or_else(|| later_local_phases::dispatch(name, args))
        .or_else(|| lifetime_donor_ranking::dispatch(name, args))
        .or_else(|| mips_hazards::dispatch(name, args))
        .or_else(|| mips_literals::dispatch(name, args))
        .or_else(|| mips_pointer_lifetime::dispatch(name, args))
        .or_else(|| mips_tail_dispatch::dispatch(name, args))
        .or_else(|| operand_focus::dispatch(name, args))
}

use crate::pyre::Regex;

/// `re.escape` (Python 3.7+): backslash before the characters that are special in a pattern.
pub fn escape(s: &[char]) -> Vec<char> {
    let mut out = vec![];
    for &c in s {
        if "()[]{}?*+-|^$\\.&~# \t\n\r\x0b\x0c".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Compile a pattern the module wrote as a literal: it is known to compile, so a failure is a bug in the engine.
pub fn rx(parts: &[&[char]], flags: u32) -> Regex {
    let p: Vec<char> = parts.iter().flat_map(|x| x.iter().copied()).collect();
    Regex::new(&p, flags).unwrap_or_else(|e| panic!("pattern {:?}: {e}", p.iter().collect::<String>()))
}

pub fn cs(s: &str) -> Vec<char> {
    s.chars().collect()
}
