# AGENTS.md

How to work in this repository (decomprepair: targeted C rewrites for near-matching decompiled functions; see
README.md). It is a pure Rust library: std only, no crates.io dependencies, no Python.

## Commands

```bash
cargo build --release     # the library (rlib + cdylib), the CLI `decomprepair`, the runners
cargo test --release      # unit tests, integration tests, the golden corpus replay: what CI runs
```

Add `--offline` when there is no network. Run one cargo command at a time: a release build takes minutes.

On a machine you share with other agents (decompdecomp's warm slots), do not run the whole suite: it compiles the
unit tests and every integration test at release level, and several agents doing that at once took the machine
down to a crawl. Run the targets your change touches and let CI run the rest: `check` on the pull request when that workflow is
enabled (merge once it passes), and always the `release` workflow after the merge, which tests everything before it
tags. A release run that fails on your merge is yours to fix.

```bash
cargo test --release -p decomprepair-engine --lib --test rule_files   # a change to the rule engine: under a CPU-minute
cargo test --release --test registry_rules   # a rule: its case in tests/registry_rules.rs
cargo test --release --lib -- <module>       # a module: its own unit tests
cargo test --release --test golden           # only when you changed an answer the recorded corpus holds
```

## Two crates

The rule engine (`src/rule_files.rs`, `src/modules/rules.rs`, and the regex engine and C scanning they stand on) is a crate of its
own, `engine/`, so a change to it doesn't compile the thousands of repair modules. `engine/lib.rs` and `engine/modules.rs` list its
files; they stay in `src/`, because decompdecomp looks for `src/rule_files.rs` in a release. The library re-exports all of it:
`crate::pyre`, `super::csource` and `decomprepair_core::rule_files` read as before.

- Code in the engine can use only what those two lists name. A module joins it by its line in `engine/modules.rs`, with everything it uses.
- What a repair module uses from an engine file is `pub` (another crate can't see `pub(crate)`), and a test that needs a repair module
  lives with that module, not in the engine.
- `cargo build --release -p decomprepair-engine --bin decomprepair-rules` builds a command that checks, lists and runs rules.

## Rules

- The library only proposes C. It never compiles, never judges a match and never depends on its callers
  (decompdecomp). Callers compile and compare.
- Everything stays `std`-only so builds and tests work offline.
- Write a new repair as a JSON rule first (`rules/<id>.json`, one file, no Rust to edit, no cargo build or test: README.md
  has the two checks), and widen the rule engine when a rule can't yet say the
  rewrite. Only a real analysis (walking blocks or scopes, liveness, computing what to write from the target's code) is a
  new module, `src/modules/<name>.rs` with `variants`, `dispatch` and `REPAIR_META`, and its pull request says which rule
  capability was considered and why it can't carry the rewrite (README.md, "Adding a repair"). Do not edit the generated module table by hand; the build script derives it from the files.
- Comments say why, often citing the case that motivated a rule. Describe a game by its kind ("a PS2 game with 3,000
  functions"), never by its title.
- No game data in the repository: no ROMs, executables, extracted code or assets. Tests use small made-up C.
- Work out what a repair needs from the function text through the shared parse index (`src/index.rs`): `csource::find`,
  `blank`, `code_only` and `integer_repair_support::view` already answer from it, and anything else derived only from the
  text (and named arguments) goes in with `index::cached(text, "module.what\0args", ...)`, so a pass computes it once
  instead of once per repair. The goal is that repairs read one shared parse rather than each re-scanning the text.
- Every behaviour change gets a test: a unit test in the module, or a case in an integration test.
- A change that alters an answer the golden corpus records is a deliberate change: say so, and regenerate the affected
  corpus lines as `tests/golden/README.md` describes. An accidental difference is a bug.
- Do not edit `tests/golden/` by hand.
- Wire format and ABI changes are breaking for every caller: keep them additive and update docs/INTERFACE.md.
- A change goes on a branch named `<type>/<short-name>` (`feat`, `fix`, `perf`, `docs`, `test`, `chore`) through a
  pull request.
- The permuter wrapper (it ran decomp-permuter's Python) and the Python binding layer were dropped; do not add them
  back here. See docs/HISTORY.md.
