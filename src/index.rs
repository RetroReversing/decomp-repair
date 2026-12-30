//! The shared parse index: what every repair works out about the same function text, worked out once.
//!
//! A draft pass asks about 1,500 repairs about one function, and most of them start the same way: `csource::find` locates the
//! definition (a `code_only` copy of the file and a regex over all of it), `integer_repair_support::view` blanks it again and checks
//! for C++, and so on. Python kept those answers in `lru_cache`s; the Rust twins recomputed them on every call, so a pass parsed the
//! same function some 640 times. This module is the one place those per-text answers live.
//!
//! An index belongs to one text and is found by its content (length, then equality), never by pointer: the repairs pass
//! copies of the source around. Each worker thread keeps the few texts it saw last, so a batch's workers each parse a function once
//! and share nothing (no lock on the hot path, as with `helpers::rx`). Anything derived from the text can be kept here with
//! `SourceIndex::cached`, under a key naming what it is and the arguments it depends on; the value must be a pure function of the
//! text and those arguments, so a cached answer is always the answer the code would compute.
use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Texts shorter than this are cheaper to parse again than to look up.
pub const MIN_LEN: usize = 256;
/// Texts each thread keeps an index for: the function a pass is on, its file, and a few variants.
const KEEP: usize = 8;

pub struct SourceIndex {
    text: Vec<char>,
    memo: RefCell<HashMap<String, Rc<dyn Any>>>,
}

impl SourceIndex {
    pub fn text(&self) -> &[char] {
        &self.text
    }

    /// The value kept under `key`, computed by `make` the first time. `key` must name everything besides the text that `make`
    /// reads (`"find\u{0}name"`), and `make` must not depend on anything else.
    pub fn cached<T: Clone + 'static>(&self, key: &str, make: impl FnOnce() -> T) -> T {
        if let Some(found) = self.memo.borrow().get(key).and_then(|v| v.downcast_ref::<T>()) {
            return found.clone();
        }
        let before = crate::pyre::gave_up_mark();
        let value = make();
        // kept, a "no match" from a search that gave up would answer the next rule, which has its whole budget and would trust it
        let after = crate::pyre::gave_up_mark();
        if after.0 == before.0 && !after.1 {
            self.memo.borrow_mut().insert(key.to_string(), Rc::new(value.clone()));
        }
        value
    }
}

/// `DECOMP_REPAIR_INDEX=0` turns the index off (every answer computed again), to compare or to rule it out.
fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("DECOMP_REPAIR_INDEX").map_or(true, |v| v != "0"))
}

thread_local! {
    static INDEXES: RefCell<Vec<Rc<SourceIndex>>> = const { RefCell::new(Vec::new()) };
}

/// The index of `text` on this thread, made if needed; `None` for a short text (compute it directly).
pub fn of(text: &[char]) -> Option<Rc<SourceIndex>> {
    if text.len() < MIN_LEN || !enabled() {
        return None;
    }
    INDEXES.with(|cell| {
        let mut list = cell.borrow_mut();
        // Compared directly: a vectorised comparison of the few kept texts (most recent first, nearly always the first) costs less
        // than hashing the whole text on every lookup, which was 4% of a pass.
        if let Some(at) = list.iter().position(|ix| ix.text.len() == text.len() && ix.text[..] == *text) {
            let found = list.remove(at);
            list.insert(0, Rc::clone(&found));
            return Some(found);
        }
        let made = Rc::new(SourceIndex { text: text.to_vec(), memo: RefCell::new(HashMap::new()) });
        list.insert(0, Rc::clone(&made));
        list.truncate(KEEP);
        Some(made)
    })
}

/// `make()` kept in `text`'s index under `key`, or simply `make()` for a short text.
pub fn cached<T: Clone + 'static>(text: &[char], key: &str, make: impl FnOnce() -> T) -> T {
    match of(text) {
        Some(index) => index.cached(key, make),
        None => make(),
    }
}

/// Drop this thread's indexes (tests, and callers that want the memory back).
pub fn clear() {
    INDEXES.with(|cell| cell.borrow_mut().clear());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_content_shares_one_index_and_short_texts_have_none() {
        clear();
        let a: Vec<char> = "x".repeat(300).chars().collect();
        let b = a.clone();
        let mut calls = 0;
        assert_eq!(cached(&a, "k", || { calls += 1; 7 }), 7);
        assert_eq!(cached(&b, "k", || { calls += 1; 8 }), 7);
        assert_eq!(calls, 1);
        let short: Vec<char> = "int f(void){}".chars().collect();
        assert!(of(&short).is_none());
        let mut other = a.clone();
        other[5] = 'y';
        assert_eq!(cached(&other, "k", || 9), 9);
    }

    #[test]
    fn keeps_only_the_last_few_texts() {
        clear();
        for k in 0..(KEEP + 2) {
            let t: Vec<char> = format!("{k:04}{}", "z".repeat(300)).chars().collect();
            of(&t);
        }
        INDEXES.with(|c| assert_eq!(c.borrow().len(), KEEP));
    }
}

#[cfg(test)]
mod gave_up_tests {
    use super::*;

    /// A search stopped by a rule's budget answers "no match"; the next rule, with its own budget, must not be told so.
    #[test]
    fn an_answer_from_a_search_that_gave_up_is_not_kept() {
        clear();
        let text: Vec<char> = "a".repeat(MIN_LEN).chars().collect();
        let search = || {
            let pattern: Vec<char> = "(?:a+)+b|a\\Z".chars().collect();
            crate::pyre::Regex::new(&pattern, 0).unwrap().search(&text, 0).is_some()
        };
        {
            let _meter = crate::pyre::Meter::start(1);
            assert!(!cached(&text, "found", search));
        }
        assert!(cached(&text, "found", || true));
    }
}
