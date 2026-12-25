//! The rule engine: `rule_files` reads, checks and runs the JSON rules, `modules::rules` applies one, and the rest is what they
//! stand on. A crate of its own because the library is thousands of repair modules in one compile (10 to 20 CPU-minutes), which a
//! change to a guard had to wait for. Nothing here may use a module that is not listed in engine/modules.rs.
//!
//! The files are where they always were, under ../src: decompdecomp reads `src/rule_files.rs` in a release's source to see whether
//! its rules can be read from a folder, and recompiles the whole library for every release when it is not there.
#[path = "../src/address_of.rs"]
pub mod address_of;
#[path = "../src/index.rs"]
pub mod index;
#[path = "../src/int_expr.rs"]
pub mod int_expr;
#[path = "../src/json.rs"]
pub mod json;
#[path = "../src/pyre.rs"]
pub mod pyre;
#[path = "../src/rule_files.rs"]
pub mod rule_files;
#[path = "../src/scan.rs"]
pub mod scan;
#[path = "../src/unicode.rs"]
pub mod unicode;
#[path = "../src/unicode_tables.rs"]
pub mod unicode_tables;
pub mod modules;
