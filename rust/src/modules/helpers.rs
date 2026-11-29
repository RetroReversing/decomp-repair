//! Helpers every module twin shares.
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

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Compiled patterns by (text, flags): Python caches `re.compile` results the same way (`re._cache`), and compiling dominated the
/// Rust twins' time (a module compiled several patterns on every call).
static COMPILED: OnceLock<Mutex<HashMap<(String, u32), Regex>>> = OnceLock::new();

/// Compile a pattern the module wrote as a literal: it is known to compile, so a failure is a bug in the engine.
/// The result is shared and cached: patterns built from a name (`re.escape(name)` pieces) are cached per distinct text.
pub fn rx(parts: &[&[char]], flags: u32) -> Regex {
    let p: String = parts.iter().flat_map(|x| x.iter().copied()).collect();
    let cache = COMPILED.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(found) = cache.lock().unwrap().get(&(p.clone(), flags)) {
        return found.clone();
    }
    let chars: Vec<char> = p.chars().collect();
    let compiled = Regex::new(&chars, flags).unwrap_or_else(|e| panic!("pattern {:?}: {e}", p));
    let mut guard = cache.lock().unwrap();
    if guard.len() > 4096 {
        guard.clear(); // patterns built from source names are unbounded: keep the table small
    }
    guard.insert((p, flags), compiled.clone());
    compiled
}

pub fn cs(s: &str) -> Vec<char> {
    s.chars().collect()
}

/// Registry metadata for a Rust-only repair module (no Python `.py` twin).
pub struct RustRepairMeta {
    pub module: &'static str,
    pub families: &'static [&'static str],
    pub needs: &'static [&'static str],
    pub order: i32,
    pub lanes: &'static [&'static str],
    pub archs: &'static [&'static str],
    pub directives: bool,
    pub sdk: bool,
}

pub fn encode_repair_meta(m: &RustRepairMeta) -> String {
    use super::fmt;
    fmt::tuple(&[
        fmt::s(&cs(m.module)),
        fmt::list(m.families, |x| fmt::s(&cs(x))),
        fmt::list(m.needs, |x| fmt::s(&cs(x))),
        fmt::i(m.order),
        fmt::list(m.lanes, |x| fmt::s(&cs(x))),
        fmt::list(m.archs, |x| fmt::s(&cs(x))),
        fmt::b(m.directives),
        fmt::b(m.sdk),
    ])
}
