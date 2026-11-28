# Batch brief (agents: read after rust/PORTING_MODULES.md)

Your modules are listed in `rust/batches/<your-batch>.txt` (one per line, smallest first). For each, in order, commit after each:
read the Python module and its imports, port it, add `tests/modgen/<module>.py`, prove it with `python tests/module_diff.py 3000 <module>`
(use `/Users/alasdairmorrison/RR/decompdecomp-source/.venv/bin/python`). Already ported (use their Rust API: `crate::modules::<name>::...`,
public Python-named functions with doc comments): `csource`, `c_scan`, `integer_abi`, `m2cfix`, `mips`, `mips_returns`, `mips_runtime`,
`mips_addresses`, `mips_regions`, `mips_search`, `mips_stack`, `symbols`, `arm_block_support`, `expression_recipes`, `layout_frontiers`, and the
other modules in `rust/src/modules/`. `repair_tokens` is a small alias module: inline what you need (see `expression_recipes.rs`).
Modules still in Python (a dependency you cannot reach from Rust): pass it as a closure parameter with a documented Python-side stand-in in the
generator's `WRAPPERS` (see `m2cfix.rs`), never silently skip behaviour. Most modules here export `variants(source, name, header='', arch=None, ...)`
returning `[(family, new_source), ...]`: the wire format for lists of tuples is in `fmt.rs`.
Generators matter: a module that returns nothing on 95% of random input proves nothing. Build inputs from the module's own docstring and the tests in
`tests/` (grep the module name) so the repair actually fires, and report the share of non-empty answers per function.
Report: branch, per module: functions, agreement counts, share of non-empty answers, anything left to Python and why, modules skipped and why.
