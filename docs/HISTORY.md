# History

decomp-repair began as a Python package inside decompdecomp, with its history kept when it moved to this repository.
Its hot paths were then ported to Rust, module by module. Each Rust twin was checked against the Python it replaced by
differential tests (random inputs from per-module generators, the regex engine against Python's `re`, the scan kernels
against their Cython originals), and new repair families were written in Rust only. When every module was ported and
verified, the Python was removed and the library became pure Rust.

The last commit that still has the Python is the one before the removal: the tag `python-final` (67d8721a). Check it out to see the Python
modules, the generators in `tests/modgen/` and the differential scripts.

`tests/golden/` keeps the answers the Python gave, recorded before it was removed, so the Rust is still tested
against it. `tests/golden/README.md` explains how to regenerate the corpus from that commit.

## Dropped

- The permuter wrapper (`permuter*.py`: `permuter`, `permuter_gen`, `permuter_local`, `permuter_initialization` and
  their helpers). It ran decomp-permuter's own Python and folder and was not part of the Rust port.
- The Python binding layer (the ctypes loader `_rust_core.py`, the registry, the rules loader and `propose`, and the
  Cython kernels and their build script). Python callers load the cdylib themselves; see INTERFACE.md.
