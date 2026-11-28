# Porting decomprepair to Rust

Plan: incremental. `rust/` is a std-only core (`cargo test --offline`); each function mirrors a `_scan.pyx` kernel
(indexes are code points, `None` = "use the Python twin"). Next: PyO3 binding (`bindings/pyo3_lib.rs.txt`, needs
crates.io), equivalence tests against `tests/test_scan_kernels.py`, then the remaining ~80 kernels, then repair modules
in the order of the registry, each keeping its Python twin until its tests pass on Rust.

Done: all 75 `_scan.pyx` kernels, each checked by tests/rust_diff.py against the Cython kernel on 20,000 random texts (`cargo build --release` in rust/, then `python tests/rust_diff.py`). Next: the PyO3 binding (needs crates.io), then the ~1,900 repair modules, simplest first; the regex-heavy ones need a regex strategy (std-only today).