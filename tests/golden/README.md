# The recorded corpus

Answers the Python implementation gave, recorded before the Python was removed from this repository. `cargo test --test golden`
(`tests/golden.rs`) sends each recorded input to the library's runner binaries and compares the answer with the recorded one.

| folder | runner | what it checks |
|---|---|---|
| `modules/` | `moddiff` | every repair module's functions (one file per module) |
| `stateful/` | `moddiff` | the modules whose API takes objects: `symbols`, `mips_stack`, `mips_callback_flow` |
| `kernels/` | `diff` | the scan kernels (recorded from the Cython originals) |
| `regex/` | `redif` | the regex engine (`pyre.rs`) against Python's `re`, with the capture span of every group |

A line is `<expected answer>TAB<the runner's input line>`; the encodings are in `src/modules/fmt.rs`. An expected answer of `ni` is
a case where the Python raised: the Rust must hand it back too. Per function the corpus keeps a few cases where the repair fires,
a couple where it does not, and the cases where Python raised, smallest first, so the whole corpus stays small enough to replay in seconds.
`{shipped rules}` in an expected answer stands for the ids of `rules/*.json`, filled in when the test runs, so shipping a rule
changes no line.

## Regenerating it

The Python scripts that produced it are in the last commit that still has them (the tag `python-final`):

```
git checkout python-final
cargo build --release --manifest-path rust/Cargo.toml
GOLDEN_OUT=/tmp/golden PYTHONPATH=src python tests/module_diff.py 500
GOLDEN_OUT=/tmp/golden PYTHONPATH=src python tests/module_diff_stateful.py 500
GOLDEN_OUT=/tmp/golden PYTHONPATH=src python tests/rust_diff.py 4000
GOLDEN_OUT=/tmp/golden PYTHONPATH=src python tests/regex_diff.py 12
```

then trim each module file to the smallest cases per kind as above. A new repair has no Python original to record from: add its
cases by hand (the expected answer is whatever you have checked by other means) or as a unit test beside the module.
