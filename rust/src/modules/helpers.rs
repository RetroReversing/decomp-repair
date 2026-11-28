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
