//! Rust twins of the library's repair modules, one file per module, named as the Python module is. Each public function
//! answers what the Python function answers (tests/module_diff.py compares them); `None` means "arguments the Python
//! reads in its own way (negative slices...)": the caller keeps the Python.
// One line per ported module: `pub mod NAME;` here and `NAME` in `dispatch` below (keep both lists sorted).
pub mod float_local_safety;
pub mod fmt;
pub mod mips_addresses;
pub mod mips_arguments;
pub mod mips_parameters;
pub mod mips_regions;
pub mod mips_search;
pub mod mips_templates;
pub mod shift_pair_sign_cast;
pub mod symbol_high_half_read;

/// `moddiff`'s entry: `name` is `module.function`, `args` the line's tab-separated arguments (see `fmt` for decoding).
/// `None`: not a ported function. A module's own `dispatch` answers `Some(answer)` for its functions.
pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    float_local_safety::dispatch(name, args)
        .or_else(|| symbol_high_half_read::dispatch(name, args))
        .or_else(|| shift_pair_sign_cast::dispatch(name, args))
        .or_else(|| mips_arguments::dispatch(name, args))
        .or_else(|| mips_templates::dispatch(name, args))
        .or_else(|| mips_parameters::dispatch(name, args))
        .or_else(|| mips_regions::dispatch(name, args))
        .or_else(|| mips_search::dispatch(name, args))
        .or_else(|| mips_addresses::dispatch(name, args))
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
