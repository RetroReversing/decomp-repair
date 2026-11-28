# Porting decomprepair to Rust

Plan: incremental. `rust/` is a std-only core (`cargo test --offline`); each function mirrors a `_scan.pyx` kernel
(indexes are code points, `None` = "use the Python twin"). Next: PyO3 binding (`bindings/pyo3_lib.rs.txt`, needs
crates.io), equivalence tests against `tests/test_scan_kernels.py`, then the remaining ~80 kernels, then repair modules
in the order of the registry, each keeping its Python twin until its tests pass on Rust.

Done (28/~90): every pub fn in rust/src/scan.rs mirrors the _scan.pyx kernel of the same name.
