# decomp-repair

Targeted C rewrites for matching decompilation. Give it a function's C. It returns variant sources, each
changing one thing the compiler is sensitive to: a literal, a local's lifetime, which register carries an
argument, how a branch is laid out, the order of stores. You compile each one with the game's original compiler
and keep it only when the bytes match.

It only proposes. It never compiles, and it never decides whether something matches: your compiler and your
judge (objdiff, a linked ROM, decomp.me) do that. That keeps it safe to run beside any matching workflow.

It complements [decomp-permuter](https://github.com/simonlindholm/decomp-permuter). The permuter makes thousands
of random tree changes. These are a few hundred deliberate rewrites, each tied to a pattern old compilers are
known for.

It started in [decompdecomp](https://github.com/RetroReversing/decompdecomp), which uses it in its repair
pipeline. This repository has kept its history. The library is now pure Rust (std only, no crates.io
dependencies); see [docs/HISTORY.md](docs/HISTORY.md) for how it got here.

## Status

MIPS first: most families and all the code readers understand MIPS (N64, PS1, PS2, PSP). Families that only read
C work for any processor. The interface may change before 1.0.

## Build

```bash
cargo build --release
```

This produces, in `target/release/`:

- the library `decomprepair_core`, as an rlib for Rust callers and as a cdylib for everything else:
  `libdecomprepair_core.dylib` (macOS), `libdecomprepair_core.so` (Linux), `decomprepair_core.dll` (Windows);
- the command line `decomprepair`, and the developer runners `moddiff`, `diff` and `redif` that the tests drive.

`cargo build --profile dist` adds whole-crate optimisation (fat LTO, one codegen unit): a much slower build for a faster
regex hot loop. Day-to-day work keeps `--release`.

## Use

From any language, through the C ABI of the cdylib (`decomprepair_dispatch`, `decomprepair_dispatch_json`,
`decomprepair_scan_dispatch`, `decomprepair_scan_dispatch_json`, `decomprepair_free`), or from a shell through the
command line. Both take a function name and its arguments in one wire format; [docs/INTERFACE.md](docs/INTERFACE.md)
describes it, the ABI and a Python `ctypes` example. To drive a search (every proposal for a function, many functions at once on a
thread pool, `seen` ids so the next round returns only new candidates) use `decomprepair_propose_json` and
`decomprepair_propose_many_json`: see "Driving a search" in the same document.

```bash
decomprepair list                      # the modules with REPAIR_META (Rust-only repairs)
decomprepair registry                  # every declared repair as JSON, one object per line (1,487)
decomprepair registry --problems       # what would stop a caller from running one (none today)
decomprepair propose f.c --function f [--header h.h] [--arch mips] [--asm f.s] [--flags "-O2 -g"] [--out DIR] [--json]
decomprepair run abs_idiom f.c --function f --asm f.s   # one declared repair
decomprepair --version
printf 'abs_idiom.negates\tu:/* 1 */ negu $v0, $a0\n' | decomprepair
# true
```

The command line reads `name<TAB>arg<TAB>arg...` lines on stdin and writes one JSON line per input, `null` when the
function has no answer.

`registry` lists what a caller can run and what each repair needs; `propose` calls every `*_repairs` family with only the
inputs it asks for and prints one proposal per file or as JSON (`python -m decomprepair` did this). It never compiles.
From Rust: `registry::declared()`, `registry::run(module, &Context)` and `propose::propose(&Given, only)`; the ABI answers
`__registry__.all` (every repair) and `__registry__.rust_only`. The repairs ported from Python are described by
`src/registry_data.rs`, generated once from the last Python commit (tag `python-final`); a Rust-only module describes itself
with `REPAIR_META`. Repairs from other sources (the JSON rules) join the list with `registry::register_extra`.

From Rust, call a module directly (`decomprepair_core::modules::abs_idiom::variants(...)`) or through
`decomprepair_core::modules::dispatch(name, args)`.

Some families need more than the C: the header, the processor (`arch`), the target's assembly (`asm`) or the compiler
flags. Each module's `REPAIR_META.needs` lists the inputs it takes; the caller leaves out what it does not have and
skips the families that need it.

## Rules

A repair can be a JSON file instead of a module (`rules/abs_idiom.json` is one; the schema is in `src/modules/rules.rs` and
`src/rule_files.rs`). The shipped rules are compiled into the library (a folder
named by `DECOMP_REPAIR_SHIPPED_RULES` replaces them, so a release that changes only `rules/` runs on a library already
built); every folder in `DECOMP_REPAIR_RULES` (separated
like PATH) is read too, the first rule with an id wins, and a file that is not a valid rule is skipped with a sentence.

```bash
decomprepair rules check FILE.json...   # each file's problems, or ok (exit 1 if any)
decomprepair rules list                 # JSON: the rules loaded (id, families, archs, lanes, order, source) and the skipped files
```

From Rust: `rule_files::load()`, `rule_files::repairs()` (`RuleRepair` with `run`), `rule_files::problems`. The reader is
`src/json.rs`. Through the wire format: `rules.problems` takes the rule's JSON text.

## Layout

```
Cargo.toml          package decomprepair-core, lib decomprepair_core (rlib + cdylib)
src/lib.rs          the crate root
engine/             the rule engine as a crate of its own: its file lists and `decomprepair-rules` (its sources stay in src/)
src/ffi.rs          the C ABI and the wire-to-JSON converter
src/service.rs      `propose` as a service: one request, or many on a worker pool, with `seen` ids for the next round
src/json.rs         a JSON reader and writer (std only), in Python's words for what it refuses
src/rule_files.rs   declarative rules: validation, loading, listing
src/pyre.rs         the regex engine (a backtracking engine with Python re semantics)
src/scan.rs         the scan kernels: text walking by code point (matching brackets, statement ends, block depth)
src/scan_dispatch.rs  the kernels by name, for the ABI and the CLI
src/unicode*.rs     the character tables the regex engine and the text helpers use
src/modules/        one file per repair module, plus shared helpers and the wire format (fmt.rs)
src/bin/            decomprepair (the CLI) and the test runners moddiff, diff, redif
tests/              Rust integration tests; tests/golden/ holds the recorded corpus
docs/               INTERFACE.md (wire format and ABI), HISTORY.md
```

Until the repository move that makes this the root layout is merged, the crate sits in `rust/` and the paths above
are relative to it.

The repair modules (`src/modules/<name>.rs`) are the families: each reads C text and returns variant sources, as
`(family, source)` pairs. Beside them are the shared readers (`csource.rs` for C text, `pattern_repairs.rs` for regex
rewrites, and the `*_util.rs` helpers). Some modules also read MIPS, ARM or x86 code to say what a byte difference
means; those are hints for a repair, never match verdicts.

## Tests

```bash
cargo test --release
```

This runs the unit tests inside the modules, the integration tests in `tests/`, and the golden corpus replay
(`tests/golden.rs`): thousands of recorded cases, each an input line and the answer the original Python library gave,
replayed through the Rust runners and compared byte for byte. See `tests/golden/README.md` for the corpus and how to
regenerate it. `tests/cli.rs` covers the command line.

## Adding a repair

Write it as a JSON rule first: most repairs find one C shape and write another, which is what a rule says. In this order:

1. A rule or family that nearly does it exists (`decomprepair rules list`, `decomprepair registry`): extend it.
2. A rule can say it: add `rules/<id>.json`, and nothing else. The build script ships every file of `rules/`. Nothing is
   compiled and no cargo test is run to add one: check it with a `decomprepair` that is already built
   (`decomprepair rules check rules/<id>.json`, then `DECOMP_REPAIR_RULES=rules decomprepair run rule:<id> FILE.c
   --function F` on C that has the shape, and on C that hasn't). The release workflow tests every shipped rule.
   A build made with `DECOMP_REPAIR_LOOSE_RULES=1` (decompdecomp's slots) reads `rules/` when it runs, so editing a
   rule there recompiles nothing and its test in `tests/registry_rules.rs` sees the new file at once. Every other
   build compiles the rules in.
3. A rule almost can: add the one capability it lacks to the rule engine (`src/modules/rules.rs`, `src/rule_files.rs`),
   named for what it checks or writes and not for your function, with its own tests; then write the rule. Rules that
   exist must load unchanged, and an unknown key must still be refused with a sentence.
   What a rule can already say goes further than one shape at one place: `substitute` rewrites every use of a name
   inside a captured block or in the rest of the body (with arithmetic on each use), `literals` reads strings as
   written, `declare` and `declare_above` add a local or an `extern`, `{=hex(a) + k:08X}` works a symbol's name out,
   and sites read the signature, the declarations and the helpers. "It renames every use" and "the name is computed"
   are not reasons for a module.
   `sort_statements` writes a run of statements that do not depend on each other in another order (by destination,
   by a record's members): "the run has any length" is not one either. The guard `every_assignment` asks how the
   value of each assignment of a local reads, for a rule that retypes a local by what it can hold.
4. Only a real analysis (walking blocks or scopes across the function, liveness, computing what to write from the
   target's code) is a new module. Its pull request says which rule capability was considered and why it can't carry the
   rewrite.

A module is one file, `src/modules/<name>.rs`; a build script generates the module table from the files, so adding the
file registers it. It has:

- `pub fn variants(...)` returning the proposals, as `(family, source)` pairs;
- `pub fn dispatch(name: &str, args: &[&str]) -> Option<String>` answering `"<name>.<function>"` calls in the wire
  format (it returns `None` for names it does not own);
- `pub const REPAIR_META: RustRepairMeta` so callers can run it without wiring: `module`, `families`, `needs` (the
  inputs `variants` takes: `source`, `name`, `header`, `arch`, `asm`, `flags`), `order` (lower runs first), `lanes`
  (`draft`, `beam`, `local`), `archs`, `directives`, `sdk`. `modules::rust_only_repairs()` lists them all.

Put unit tests in the file (`#[cfg(test)] mod tests`). Keep it std-only. Comments say why a rule exists, ideally citing
the case that motivated it. Do not put game data in the repository, only small made-up C.

## License

AGPL-3.0-only (`LICENSE`), like decompdecomp, which this code comes from. Some readers began in decomp.wtf
(`LICENSE-decomp.wtf`).

**Driving a whole search.** `search::Searcher` (docs/INTERFACE.md, "The search engine") is the deep permuter's strategy as a state machine: it hands out candidates, takes back their scores and decides what to try next; the caller still compiles and judges.
