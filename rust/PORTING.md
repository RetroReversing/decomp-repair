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

## Modules: progress and plan

Wave 1 (merged): 32 leaf modules, via per-agent clones (`rust/PORTING_MODULES.md` is the procedure), re-checked after the merge
(`tests/module_diff.py 3000` and `tests/module_diff_stateful.py 3000`). After a merge run `python tools/register_modules.py`.
`permuter_clone` stays Python (it deep-copies live Python objects).

The dependency graph has cycles and a few hubs everything imports: `integer_repair_support` (1,280 importers), `pattern_repairs` (851),
`csource` (823), `mips` (135), `local_flow` (79), `c_scan`, `line_scan`, `arm_block_support`, `m2cfix`. Port the hubs first, then
the modules above them. Wave 2a: csource/c_scan/integer_abi/m2cfix; mips/mips_returns/mips_runtime/arm_block_support/...; the other
modules whose dependencies are already done. Wave 2b: pattern_repairs and its dependencies, integer_repair_support, local_flow, line_scan.
