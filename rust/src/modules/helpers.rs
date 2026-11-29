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

/// Compile a pattern the module wrote as a literal: it is known to compile, so a failure is a bug in the engine.
pub fn rx(parts: &[&[char]], flags: u32) -> Regex {
    let p: Vec<char> = parts.iter().flat_map(|x| x.iter().copied()).collect();
    Regex::new(&p, flags).unwrap_or_else(|e| panic!("pattern {:?}: {e}", p.iter().collect::<String>()))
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
