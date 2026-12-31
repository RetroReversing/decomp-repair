//! decomprepair core: Rust twins of `_scan.pyx`'s kernels. Indexes are code points (as in Python), so inputs
//! are `&[char]`. `None` from a `checked` entry means "arguments the Python twin reads its own way": fall back.

// the rule engine and what it stands on, a crate of its own: engine/lib.rs
pub use decomprepair_engine::{address_of, index, int_expr, json, pyre, rule_files, scan, unicode, unicode_tables};

pub mod scan_dispatch;

pub mod ffi;
pub mod modules;
pub mod value;
pub mod registry;
mod registry_data;
pub mod propose;
pub mod refused_calls;
pub mod service;
pub mod rule_registry;
pub mod search;
pub mod search_rows;
pub mod search_regions;
pub mod search_feedback;
mod search_rows_tables;
