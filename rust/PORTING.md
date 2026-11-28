# Porting decomprepair to Rust

Plan: incremental. `rust/` is a std-only core (`cargo test --offline`); each function mirrors a `_scan.pyx` kernel
(indexes are code points, `None` = "use the Python twin"). Next: PyO3 binding (`bindings/pyo3_lib.rs.txt`, needs
crates.io), equivalence tests against `tests/test_scan_kernels.py`, then the remaining ~80 kernels, then repair modules
in the order of the registry, each keeping its Python twin until its tests pass on Rust.

Done (46/~90), each checked by tests/rust_diff.py against the Cython kernel on 20,000 random texts: every pub fn in rust/src/scan.rs mirrors the _scan.pyx kernel of the same name. Next: from `_boundary_char`/`left_boundary` (_scan.pyx line 1072) on.
