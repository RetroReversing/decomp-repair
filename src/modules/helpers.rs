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
thread_local! {
    static LOCAL: std::cell::RefCell<HashMap<(String, u32), Regex>> = std::cell::RefCell::new(HashMap::new());
}

/// Compile a pattern the module wrote as a literal: it is known to compile, so a failure is a bug in the engine.
/// The result is shared and cached: patterns built from a name (`re.escape(name)` pieces) are cached per distinct text.
///
/// `#[track_caller]`: an app's crash report named only this file for a pattern with an open bracket (source text put in
/// unescaped), so nothing said which of the thousands of callers built it. The panic names the caller's line.
#[track_caller]
pub fn rx(parts: &[&[char]], flags: u32) -> Regex {
    let p: String = parts.iter().flat_map(|x| x.iter().copied()).collect();
    // Each thread compiles and keeps its own patterns, with no lock and no shared object: every module asks for its patterns
    // on every call, and a table behind one mutex made threads wait for each other (8 threads ran only 1.6x faster than one),
    // while handing every thread clones of the same `Arc` made them fight over its reference count instead. A pattern costs
    // microseconds to compile, once per thread.
    let key = (p, flags);
    if let Some(found) = LOCAL.with(|c| c.borrow().get(&key).cloned()) {
        return found;
    }
    let chars: Vec<char> = key.0.chars().collect();
    let compiled = match Regex::new(&chars, flags) {
        Ok(compiled) => compiled,
        Err(e) => panic!("pattern {:?}: {e}", key.0),  // (not in a closure: that would name this line again)
    };
    LOCAL.with(|c| {
        let mut local = c.borrow_mut();
        // Patterns built from source names are unbounded, so the table is emptied when full; at 4,096 a draft pass's batch
        // (about 1,500 repairs, several patterns each, a few with the function's own names) emptied it over and over and
        // recompiled the same patterns: 32,768 made the batch 6% faster on 20 functions of 15 MIPS games.
        if local.len() > 32768 {
            local.clear();
        }
        local.insert(key, compiled.clone());
    });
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
