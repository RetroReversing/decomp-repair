//! The shared parse index: what every repair works out about the same function text, worked out once.
//!
//! A draft pass asks about 1,500 repairs about one function, and most of them start the same way: `csource::find` locates the
//! definition (a `code_only` copy of the file and a regex over all of it), `integer_repair_support::view` blanks it again and checks
//! for C++, and so on. Python kept those answers in `lru_cache`s; the Rust twins recomputed them on every call, so a pass parsed the
//! same function some 640 times. This module is the one place those per-text answers live.
//!
//! An index belongs to one text and is found by its content (length, hash, then equality), never by pointer: the repairs pass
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
    hash: u64,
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
        let value = make();
        self.memo.borrow_mut().insert(key.to_string(), Rc::new(value.clone()));
        value
    }
}

fn hash_of(text: &[char]) -> u64 {
    // FNV-1a over the code points: equality is checked anyway, the hash only skips texts of the same length.
    let mut h: u64 = 0xcbf29ce484222325;
    for &c in text {
        h ^= c as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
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
    let hash = hash_of(text);
    INDEXES.with(|cell| {
        let mut list = cell.borrow_mut();
        if let Some(at) = list.iter().position(|ix| ix.hash == hash && ix.text.len() == text.len() && ix.text[..] == *text) {
            let found = list.remove(at);
            list.insert(0, Rc::clone(&found));
            return Some(found);
        }
        let made = Rc::new(SourceIndex { text: text.to_vec(), hash, memo: RefCell::new(HashMap::new()) });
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
