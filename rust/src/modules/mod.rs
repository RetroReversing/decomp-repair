//! Rust twins of the library's repair modules, one file per module, named as the Python module is. Each public function
//! answers what the Python function answers (tests/module_diff.py compares them); `None` means "arguments the Python
//! reads in its own way (negative slices...)": the caller keeps the Python.
// One line per ported module: `pub mod NAME;` here and `NAME` in `dispatch` below (keep both lists sorted).
pub mod compose;
pub mod difflib;
pub mod eq_or_ne_switch;
pub mod float_local_safety;
pub mod frame_tail_spill_unwrap;
pub mod fmt;
pub mod m2c_field_record_view;
pub mod mips_callback_flow;
pub mod mips_stack;
pub mod permuter_focus_lines;
pub mod symbols;

/// `moddiff`'s entry: `name` is `module.function`, `args` the line's tab-separated arguments (see `fmt` for decoding).
/// `None`: not a ported function. A module's own `dispatch` answers `Some(answer)` for its functions.
pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    float_local_safety::dispatch(name, args)
        .or_else(|| compose::dispatch(name, args))
        .or_else(|| eq_or_ne_switch::dispatch(name, args))
        .or_else(|| frame_tail_spill_unwrap::dispatch(name, args))
        .or_else(|| m2c_field_record_view::dispatch(name, args))
        .or_else(|| mips_callback_flow::dispatch(name, args))
        .or_else(|| mips_stack::dispatch(name, args))
        .or_else(|| permuter_focus_lines::dispatch(name, args))
        .or_else(|| symbols::dispatch(name, args))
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
