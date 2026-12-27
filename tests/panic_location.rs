//! A capture group that didn't take part panics in `pattern_repairs::span`; an app's crash report then named only the
//! helper's line, not the repair that asked. The panic names the caller's line (`#[track_caller]`). `group` reads such a
//! group as empty instead, as Python's `m.group(k) or ''` did. A pattern that doesn't compile (`rx`) names its caller too.
//! (Its own test binary: it replaces the process's panic hook.)
use decomprepair_core::modules::helpers::rx;
use decomprepair_core::modules::pattern_repairs::{group, re, re_m, span};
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
    let compiled = std::panic::catch_unwind(|| rx(&[&['(', 'a']], 0));
    let wrapped = [std::panic::catch_unwind(|| re("(a")), std::panic::catch_unwind(|| re_m("(a"))];
    let grouped = std::panic::catch_unwind(|| group(&text, &m, 1).len());
    std::panic::set_hook(previous);
    assert!(spanned.is_err() && compiled.is_err() && wrapped.iter().all(|r| r.is_err()));
    assert_eq!(grouped.ok(), Some(0));
    assert_eq!(group(&text, &m, 0).len(), 3);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 4);
    assert!(seen.iter().all(|file| file.ends_with("panic_location.rs")), "{seen:?}");
}
