//! decomprepair core: Rust twins of `_scan.pyx`'s kernels. Indexes are code points (as in Python), so inputs
//! are `&[char]`. `None` from a `checked` entry means "arguments the Python twin reads its own way": fall back.

pub mod scan;
pub mod scan_dispatch;

pub mod address_of;
pub mod pyre;
pub mod index;
pub mod ffi;
pub mod modules;
pub mod unicode;
pub mod unicode_tables;
pub mod value;
pub mod registry;
mod registry_data;
pub mod propose;
pub mod service;
pub mod int_expr;
pub mod json;
pub mod rule_files;
pub mod rule_registry;
pub mod search;
pub mod search_rows;
pub mod search_regions;
pub mod search_feedback;
mod search_rows_tables;
