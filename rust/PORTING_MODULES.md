# Porting a repair module to Rust (agents: read this first)

Goal: every `src/decomprepair/<module>.py` gets a std-only Rust twin `rust/src/modules/<module>.rs` that answers exactly what
the Python answers, proven by a differential test. No crates (the sandbox blocks crates.io): use std, `crate::scan` (the 75
scan kernels, code-point indexed, `None` = leave to Python) and `crate::pyre` (a Python-compatible regex engine: `Regex::new(&[char], flags)`,
`search`, `match_at`, `find_all`, captures as `Vec<Option<usize>>` start/end pairs, `names`). `modules/mod.rs` has `escape` (re.escape), `rx`, `cs`.

For each module:
1. Read the Python module and every sibling it imports. Port public functions that other modules or `REPAIR` call, plus
   the helpers they need. A function whose Python behaviour depends on something you cannot reproduce (a sibling not yet ported,
   a huge dependency chain) may return `None` ("keep the Python") only for arguments outside a clearly stated domain: say which in a doc comment.
2. `rust/src/modules/<module>.rs`: the port plus `pub fn dispatch(name: &str, a: &[&str]) -> Option<String>` decoding args with
   `modules/fmt.rs` and answering in its spellings. Register: `pub mod <module>;` and one arm in `dispatch` in `modules/mod.rs`.
3. `tests/modgen/<module>.py`: `FUNCTIONS = {"<module>.<function>": generator}`; a generator takes `random.Random` and returns the argument
   list. Generate inputs that reach the function's real branches (use `tests/modgen/common.py` and the module's own docstrings/tests in
   `tests/` for realistic C or assembly-shaped text), so both answers in each branch occur. Check the answer mix is not all one value.
4. `cargo build --offline --release` in `rust/`, then `python tests/module_diff.py 3000 <module>` with
   `/Users/alasdairmorrison/RR/decompdecomp-source/.venv/bin/python` (it imports the Python module from `src/`). Fix the Rust until every
   case agrees (print the mismatching case). Never edit the Python modules. Never weaken the generator to hide a mismatch.
5. Commit per module on your branch: "Port <module> to the Rust core". Do not push, do not touch other agents' files.

Semantics to keep: Python `str.strip`/`isspace` = `scan::py_isspace`; slicing with negative indexes, `IndexError`, keyword arguments and
defaults; dict/set ordering (insertion order for dicts, sort where Python sorts); `re` semantics are the engine's.
If a function raises in Python for some input, the Rust must return `ni` for it.
