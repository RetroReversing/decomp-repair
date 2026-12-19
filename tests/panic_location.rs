//! A capture group that didn't take part panics in `pattern_repairs::span`/`group`; an app's crash report then named only
//! the helper's line, not the repair that asked. The panic names the caller's line (`#[track_caller]`).
//! (Its own test binary: it replaces the process's panic hook.)
use decomprepair_core::modules::pattern_repairs::{group, span};
use std::sync::{Arc, Mutex};

#[test]
fn a_missing_group_panics_at_the_callers_line() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = seen.clone();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(at) = info.location() {
            record.lock().unwrap().push(at.file().to_string());
        }
    }));
    let text: Vec<char> = "abc".chars().collect();
    let m = vec![Some(0), Some(3), None, None];
    let spanned = std::panic::catch_unwind(|| span(&m, 1));
    let grouped = std::panic::catch_unwind(|| group(&text, &m, 1).len());
    std::panic::set_hook(previous);
    assert!(spanned.is_err() && grouped.is_err());
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert!(seen.iter().all(|file| file.ends_with("panic_location.rs")), "{seen:?}");
}
