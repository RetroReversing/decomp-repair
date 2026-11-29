# AGENTS.md

How to work in this repository (decomprepair: targeted C rewrites for near-matching decompiled functions; see README.md).

## All new code is Rust-only

We are migrating `decomprepair` away from Python. **All new repair families, helpers, and scanner code MUST be written in Rust (`rust/src/`) — do NOT add new `.py` repair modules or new Python logic.**

- Add new repair families as **Rust-only modules** in `rust/src/modules/<name>.rs`:
  1. Implement `pub fn variants(...) -> Vec<(Vec<char>, Vec<char>)>` (or `Option<Vec<...>>`), `pub fn dispatch(name: &str, args: &[&str]) -> Option<String>`, and `pub const REPAIR_META: crate::modules::RustRepairMeta = ...;`.
  2. Run `python tools/register_modules.py` to register the module in `rust/src/modules/mod.rs`. The registry (`src/decomprepair/registry.py`) discovers Rust-only modules automatically via `_rust_core.rust_only_repairs()` — no `.py` twin file is created.
  3. Add unit tests directly in the Rust module (`#[cfg(test)] mod tests { ... }`) and verify with `cargo test --offline --manifest-path rust/Cargo.toml` and `uv run python src/decomprepair/native_build.py --rust-only`.
- Keep `rust/` `std`-only (no external crates) so `cargo test --offline` stays fast and offline-safe.
- Existing Python modules remain only until ported and removed; only touch Python files when maintaining the minimal FFI/registry bridge (`src/decomprepair/_rust_core.py`, `src/decomprepair/registry.py`) or fixing a bug in an unported legacy module.

## Legacy Cython kernels (maintenance only)

Do not add new `.pyx` kernels; write new scanning or text-walking code in Rust (`rust/src/scan.rs` or `rust/src/modules/`). For existing typed kernels in `src/decomprepair/_scan.pyx`:

1. **A plain-Python twin stays.** The Python function keeps its name with a leading underscore (`_close`) and is the
   fallback: the module imports the kernel when it is built (`try: from . import _scan`) and rebinds the public name, and
   hands the twin back to the kernel (`_scan.python_close = _close`) for what the kernel doesn't take.
   A module's *own* private matcher (`_close` in a repair module) keeps its loop as `_python_close`, binds `_close =
   _python_close`, and replaces `_close` with a small wrapper over the shared kernel when `_scan` imports
   (`_scan.close_if` / `_scan.close_every`, which answer `NotImplemented` for arguments the loop reads its own way). New
   modules need no matcher of their own: use `c_scan` or `pattern_repairs.close`.
2. **Odd arguments go back to the twin.** A negative offset, an offset past the text, brackets longer than one character,
   an empty word: whatever the Python version treats in its own way (indexing from the end, raising `IndexError`) is
   delegated to it, so every answer and every exception stays the twin's.
3. **An equivalence test.** `tests/test_scan_kernels.py` compares the kernel with its twin on 20,000 random texts built
   from the characters the scan cares about (include multi-byte characters, newlines and odd offsets), comparing exceptions
   too, and checks the library uses the kernel when it is built. The test skips when the kernel is not built.
4. **Measure it.** A new kernel's pull request says its per-call time against the Python version on a real function's
   text. Use CPU time (`time.process_time`), not wall time: the machine is often busy.
5. **It builds in seconds and is on by default.** `python src/decomprepair/native_build.py` builds `KERNELS`; the bundles
   of decompdecomp run it. Run the test suite with the kernel built and with it removed (`native_build.py --clean`).

6. **Build with `native_build.py`, not `cythonize` by hand.** It stamps each built file with its source's SHA-256,
   and the library passes over a build whose stamp does not match (`_native_guard.py`): an unstamped or outdated build
   is ignored and the Python twin answers.

## Legacy Python conventions (maintenance only)

Existing Python modules are being retired in favor of Rust (`rust/src/modules/`). When maintaining existing Python code:
`native_build.py --all` (which decompdecomp's app runs in the background) compiles legacy Python modules into one library
(`_compiled-<hash>.<abi>.bin`). Every existing `.py` module must get through Cython (`tests/test_native_modules_translate.py`). It rejects, or its compiler crashes
on, unpacking a slice (`a, b = rows[i:i + 2]`: write `list(...)` around it), a conditional between tuples of different
lengths (use lists) and `a, b, c = *pair, x`. A module run as a program stays out (`INTERPRETED`).

## Other conventions

- New repair modules are Rust-only (`rust/src/modules/<name>.rs` with `pub const REPAIR_META`) and need no `.py` file and no wiring in the app.
- The library never imports `decompnet`, and never compiles or judges: it only proposes C.
- `uv run ruff check src tests`, `cargo test --offline --manifest-path rust/Cargo.toml`, and `uv run python src/decomprepair/native_build.py --rust-only` must pass.
- The Python tests run with `pytest -n 4`; two of them
  (`tests/test_library.py`, `tests/test_registry.py`) race over probe files the registry tests write into the package,
  so they can fail under `-n` and pass when run alone.
- A change goes on a branch named `<type>/<short-name>` (`feat`, `fix`, `perf`, `docs`, `test`, `chore`) through a pull
  request; releases are tagged by the release workflow, and decompdecomp's `library-pin.yml` follows them.
