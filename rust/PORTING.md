# Porting decomprepair to Rust

Plan: incremental. `rust/` is a std-only core (`cargo test --offline`); each function mirrors a `_scan.pyx` kernel
(indexes are code points, `None` = "use the Python twin"). Next: PyO3 binding (`bindings/pyo3_lib.rs.txt`, needs
crates.io), equivalence tests against `tests/test_scan_kernels.py`, then the remaining ~80 kernels, then repair modules
in the order of the registry, each keeping its Python twin until its tests pass on Rust.

Done: all 75 `_scan.pyx` kernels, each checked by tests/rust_diff.py against the Cython kernel on 20,000 random texts (`cargo build --release` in rust/, then `python tests/rust_diff.py`). Next: the PyO3 binding (needs crates.io), then the ~1,900 repair modules, simplest first; the regex-heavy ones need a regex strategy (std-only today).
## Regex engine (rust/src/pyre.rs)

1,862 of the 1,899 modules use `re` (about 24,000 call sites: lookaround, named groups and backreferences, conditionals,
possessive quantifiers, inline flags). `pyre.rs` is a std-only, Python-compatible backtracking engine (explicit stack, so
no recursion per character). `tools/harvest_patterns.py` collects the 4,544 literal patterns the library compiles;
`tests/regex_diff.py` (with `cargo build --release` in rust/) compares the engine with Python's `re` on each, on texts
generated from the pattern's own parse tree and mutated, comparing every group's span: 0 mismatches, 0 refused.
Approximations: `\d` and case folding outside ASCII. A pattern the engine refuses (`Err`) keeps Python's `re`.
