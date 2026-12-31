# Interface

The library is called through its C ABI (the cdylib) or its command line. Both take a function name and its
arguments as text in one wire format.

## Function names

- A module function is `module.function`, for example `abs_idiom.variants` or `abs_idiom.negates`. The module is the
  file name in `src/modules/`.
- A scan kernel is a plain name, for example `close` or `brace_balance` (`src/scan_dispatch.rs`).

## Arguments

Arguments are strings joined by TAB. A call with no arguments passes an empty string. Each argument is encoded:

| value | encoding |
|---|---|
| text | `u:` followed by the UTF-8 text with these escapes: `\\` for a backslash, `\T` tab, `\N` newline, `\C` comma, `\L` `[`, `\R` `]`, `\P` `(`, `\Q` `)`, `\E` `=`, `\B` `{`, `\D` `}`. Tab and newline must be escaped; a lone `\` before another letter is kept as written. |
| int | decimal, `-12` |
| bool | `1` or `0` |
| none | `none` |
| list | `[x,y,z]`, items encoded the same way (a tuple is encoded as a list; bytes as a list of ints; a dict as a list of `[key,value]` lists) |

The ABI and the CLI always use the `u:` text form. (The runner `moddiff` instead takes text as hex code points joined
by `.`, `-` for empty; it is for the differential tests.) Which arguments a function takes, and in what order, is
the function's own: read its arm in the module's `dispatch`. For the repairs it is the source text, the function
name, then the optional inputs (`asm`, `header`, ...) named in `REPAIR_META.needs`.

## Results

The raw answer is one of: `ni` (no answer: the function does not exist, or the arguments are ones the original reads
its own way), `none`, `i:N`, `b:0` or `b:1`, `u:<escaped text>` (same escapes), `[a,b,...]`, `(a,b,...)`.

The `_json` entry points and the CLI convert it to JSON: lists stay arrays, a tuple becomes `{"t":[...]}`, text is
unescaped and JSON-quoted, `b:` is a boolean, `i:` a number, `none` is `null`. `ni`, an unknown name, a panic or an
answer that is not in the wire format give no result (a null pointer from the ABI, `null` from the CLI). A dict or a set is no
part of this form (`{}` is not in the wire format of the untagged entry points: null); see "Tagged JSON" below.

### Tagged JSON: dicts and sets

`decomprepair_dispatch_json2` takes the same arguments as `decomprepair_dispatch_json` and answers the same JSON, except that
containers a Python function answers as a dict or a set are tagged, as a tuple is `{"t":[...]}`:

| Python | JSON |
|---|---|
| tuple | `{"t":[a,b]}` |
| dict | `{"d":[[key,value],...]}` (`{}`: `{"d":[]}`), pairs in the Python's insertion order, keys and values tagged the same way |
| set, frozenset | `{"s":[a,b]}` (empty: `{"s":[]}`), items in sorted order |

The tags are the library's own: a caller reads an object with exactly one key `t`, `d` or `s` as a tuple, dict or set (a plain
JSON object never appears in an answer). An arm that answers a set or a record writes it as one only in this mode, so the other
entry points (`decomprepair_dispatch`, `decomprepair_dispatch_json`, the CLI, `decomprepair_dispatch_many`) answer exactly what they
always did: a set as a list, a record as the tuple of its values. Arms moved so far: the sets of `csource.condition_names`,
`mips_addresses.addresses`, `mips_live_return_address.stores`, `operand_focus.offsets`, `repair_localisation.lines`,
`loop_sentinel_repairs.target_sentinels`, the set inside `mips_arguments.evidence` and `mips_runtime.entry_context`; the record of
`mips_local_storage.read`; and the dicts `mips_stack.layout` / `repair_layout` and `mips_source_recovery` already wrote braces
(`{key=value,...}` in the wire form, an empty dict `{}`, an empty set `{~}`), which the untagged converter cannot read and answers
null for. A function whose Python answer is a dict or set but whose arm has not moved still answers lists and tuples in both modes.

`abs_idiom.variants` with a source, name, asm and header, for example, answers
`[{"t":["abs_idiom","void f(s32 a) {...}"]}]` (control characters such as newline are written as `\u000a`): a list of `(family, source)` pairs.

## C ABI

All in `src/ffi.rs`; names are unmangled and the ABI is `extern "C"`.

```c
uint8_t *decomprepair_dispatch(const uint8_t *name, size_t name_len,
                               const uint8_t *args, size_t args_len, size_t *out_len);
uint8_t *decomprepair_dispatch_json(...same...);
uint8_t *decomprepair_scan_dispatch(...same...);
uint8_t *decomprepair_scan_dispatch_json(...same...);
void decomprepair_free(uint8_t *ptr, size_t len);
uint8_t *decomprepair_dispatch_json2(...same...);   // tagged JSON, see above
uint8_t *decomprepair_functions_json(size_t *out_len);
uint8_t *decomprepair_version(size_t *out_len);
```

- `name` and `args` are UTF-8 (`args` the tab-joined encoded arguments; null or length 0 means none).
- The result is a newly allocated UTF-8 buffer whose length is written to `*out_len`, or null when there is no
  result (`*out_len` is 0). `out_len` and `name` must not be null.
- Free every non-null result with `decomprepair_free(ptr, len)`; never with `free`.
- Panics are caught inside the call and give null. The raw-text escape mode is set per call on the calling thread.
- `decomprepair_dispatch_many(requests, len, threads, out_len)` runs many `dispatch` calls at once on `threads` workers
  (0: one per core) with no lock held by the caller: one call per line, `name` TAB `args` (the wire format escapes
  newlines). The answer is each call's answer in order, written `<byte length>\n<answer>`, `ni` for a declined or
  panicked call. Additive: callers that never ask it see nothing new.
- `decomprepair_functions_json(out_len)` answers every function the dispatcher serves, so a caller need not read the Rust sources: a JSON
  array of `{"name": "module.function", "module", "function", "arity", "params", "kw_only", "prefix_stripped"}` and, for each scan kernel,
  `{"name", "kernel": true}`. `arity` is how many arguments the arm reads (its highest `a[N]` + 1). `params` is the parameter names
  in call order and `kw_only` those among them that are keyword-only, for the `variants` of a declared repair or a `*_repairs`
  module (the Python signature), and `null` for the other functions, whose names the library does not know. `prefix_stripped` marks
  a module whose arms read another shape of call than the Python function's. Built once per process.
- `decomprepair_version(out_len)` answers the crate version (`CARGO_PKG_VERSION`) as text. Free both with `decomprepair_free`.
- A `variants` call whose `flags` argument is a text (`flags='-O2'`) is read as the Python reads a string: one flag per character,
  the list `[-, O, 2]`, so it no longer declines.
- `mips_callback_flow.trace` takes its functions either positionally (`[name, rom, size, vram, handwritten]`) or as the record the
  Python callers pass (`{'name', 'rom', 'size', 'vram'[, 'handwritten']}`, written as a dict argument: a list of `[key,value]`
  pairs); a missing `handwritten` is false.
- `decomprepair_dispatch` takes a `module.function` name; `decomprepair_scan_dispatch` a kernel name. The `_json`
  forms return JSON instead of the raw wire format.
- The `dispatch` entry points (and `decomprepair_dispatch_many`) let one regular-expression match backtrack up to 500 million
  steps (`service::DISPATCH_STEP_BUDGET`, env `DECOMPREPAIR_STEP_BUDGET`), where the library's own searches stop at 5 million
  (`pyre::STEP_BUDGET`): a caller compares those answers with the Python `re` ones, which have no limit, and a repair that
  gave up early answered nothing where Python answered something.

## Command line

`decomprepair` reads `name<TAB>arg<TAB>arg...` lines on stdin and writes one JSON line each (a module function first,
else a scan kernel; `null` for no result; an empty line is skipped). `decomprepair list` prints the registered
repair modules (those with `REPAIR_META`); `decomprepair --version` prints the version.

Four subcommands take ordinary arguments instead of the line protocol:

- `decomprepair registry` prints every declared repair as a JSON array, one object per line, with `module`, `families`,
  `needs`, `order`, `lanes`, `archs`, `directives`, `sdk`, `rule`, `rust_only` and `params` (the signature of
  `<module>.variants`: `name`, `kind` `pos`/`kw`, `default` in the argument encoding or null when required).
  `registry --problems` prints what would stop a caller from running a repair (nothing, when the registry is sound).
- `decomprepair run MODULE FILE.c --function NAME [--header F] [--asm F] [--arch A] [--flags "..."]` runs one declared
  repair and prints `[{"family":..,"source":..},...]`; exit 1 with a message when it cannot run.
- `decomprepair propose FILE.c --function NAME [--header F] [--asm F] [--arch mips|ppc|x86|arm] [--flags "..."]
  [--only MODULE]... [--out DIR] [--json] [--timing]` runs every `*_repairs` family that has the inputs it needs and prints
  `N proposals from M of K families in T ms` (`--out`: one `NNN_family.c` per proposal; `--json`: `proposals`, `timings`,
  `ms` as `python -m decomprepair --json` did). Families whose input is missing are skipped (`needs asm`); a family the
  library has no answer for (`ni`: the original read those arguments its own way) is reported as `handed back`.

## A caller's router: `diff_gated_repairs`

`diff_gated_repairs.proposals(source, name, header, arch, toolchain, rows, asm, flags[, max_bytes[, big_endian]])` is decompdecomp's
router from a measured MIPS difference (`rows`, `[marker, target, candidate]` triples) to the families worth compiling,
as its Deep Permuter's saved-draft and draft-restart passes call it (no jump tables, resolver or game data). It moves here
path by path: it answers `[(family, source)]` where the whole path is here (non-MIPS, an ungated toolchain, IDO 7.1, EGCS,
IDO 5.3) and `ni` where it is not yet, so the caller keeps its own router there. `diff_gated_repairs.covers(arch, toolchain)`
says which without rows; `diff_gated_repairs.measured_prefix(...)` (same arguments) is the part every gated toolchain shares
(the three measured families and the KMC prefix block). `diff_gated_repairs.kmc_library_blocks(...)` (same arguments, with
optional `max_bytes` and `big_endian`) answers a 4-element list `[prefix, early_tail, mid_tail, late_tail]` of
`[(family, source)]` for KMC GCC when no callbacks (`resolve`, `read_data`, `symbols`) are given, running all library
families plus `target_guard_width_diff_repairs`, `target_edge_diff_repairs`, and `target_schedule_diff_repairs` in one pass.

## The registry

`registry::declared()` (Rust) lists every repair with the fields of the Python `registry.declared()`: `needs` are the
`variants` parameters the caller supplies, a subset of `source name header arch asm flags words callees tables rows`, where
`words`, `callees`, `tables` and `rows` are optional (the parameter's default is used when the caller has none); `callees` is one text of related
C: the function's callees, or, for `static_helper_caller_unit`, the functions that call it (a caller that has them runs that module
with them and judges the child at the level the file was built at); `order` (lower
first, ties by module name), `lanes` (`draft`, `beam`, `local`), `archs` (empty: any), `directives` (reads the function's
own `#define` lines), `sdk` (also useful on imported SDK source). `registry::run(module, &Context)` calls
`<module>.variants` with every parameter in signature order (keyword-only ones included): the context's value for a need,
else the parameter's default. A caller over the ABI does the same from `__registry__.all`, which answers a list of tuples
`(module, families, needs, order, lanes, archs, directives, sdk, rust_only, rule, params)` with `params` a list of
`(name, kind, default text or none)`. `__registry__.rust_only` keeps its original eight-field form.

The table behind it, `src/registry_data.rs`, was generated once from the last Python commit; the Rust-only modules declare
themselves with `REPAIR_META`. JSON rule repairs are not in the table: an implementation calls `registry::register_extra`
with a function returning `Repair`s (`rule: true`, a `custom` function that produces their children) and `declared()` then
includes them, sorted with the rest.

## Driving a search: `propose` as a service

The library never compiles or judges. One request returns one pass over the repair families for one function; the loop "compile
every candidate, keep the best, ask again on it" is the caller's, and these entry points make that loop cheap.

```c
uint8_t *decomprepair_propose_json(const uint8_t *request, size_t len, size_t *out_len);
uint8_t *decomprepair_propose_many_json(const uint8_t *requests, size_t len, size_t threads, size_t *out_len);
void     decomprepair_set_stack_mb(size_t mb);
```

Free every returned buffer with `decomprepair_free(ptr, out_len)`. A null is returned only for a null or non-UTF-8 request.

**A request** is a JSON object:

| field | meaning |
|---|---|
| `source`, `name` | the function (required) |
| `header`, `arch`, `asm`, `flags`, `callees`, `language`, `int_bits` | what the families may read, as for `decomprepair propose` |
| `only` | limit the pass to these modules |
| `seen` | ids of candidates already tried (see below): they are left out |
| `timing` | `true`: also return each family's time |
| `tag` | anything; returned unchanged, to pair answers with requests |

**The answer** is `{"tag", "proposals": [{"id", "family", "module", "source"}], "ms", "skipped": [{"module", "reason"}]}`, or
`{"tag", "error": "..."}` for a bad request. `id` is 16 hex digits, a hash of the candidate's exact text (FNV-1a, stable across
runs and machines). Keep the ids of what you compiled and send them as `seen` next round: the library returns only candidates you
have not tried, in the same order. Candidates equal to the given source are never returned. Dedupe is by exact text on purpose:
old compilers can schedule by line, so a candidate that differs only in spacing is a different candidate.

**Many functions at once.** `decomprepair_propose_many_json` takes a JSON array of requests and returns a JSON array of answers in
the same order, computed on up to `threads` workers (0: one per core) inside the one call, so the caller holds no interpreter lock
meanwhile. Send as many functions as you have cores to feed, and compile the answers as they come back.

**One declared repair.** `decomprepair_run_json` is `registry.run(module, **context)`: the request is
`{"module": "clean_rewrite", "context": {"source": ..., "name": ..., "header": ..., "arch": ..., "asm": ..., "flags": [...],
"words": {symbol: word}, "callees": ..., "tables": [...], "rows": [[marker, target, candidate], ...]}, "tag": ...}`, the answer `{"tag", "children": [{"family", "source"}]}`.
When it did not answer, `{"tag", "error", "kind"}` with `kind` one of `unknown` (not a declared repair), `missing` (a needed context
key was not given), `handed_back` (the library declines these arguments: keep your own answer), `malformed`, `panic`, `request`.
A `null` context value is passed as none, as the old Python registry passed `arch=None`. `decomprepair_run_many_json` takes an
array of such requests and `threads` and answers them in order on the worker pool: one call for a whole pass over a function.
It also takes an object `{"contexts": [context, ...], "requests": [...]}` whose requests give `"context": <index>` instead of an
object: a pass sends each function's source and header once rather than once per repair (a 20-function pass: 144 MB of JSON
down to 5 MB), and the library parses and encodes them once. The answers are the same; an index with no context is a `request`
error for that request.
**Refused call-argument children.** A module name of `call_slots.refused` is no declared repair: `decomprepair_run_json` answers
it with the children that the call-argument guard (`modules::call_slots`) refused of `context.source`, from the modules that drop
arguments and from every rule. They may call a callee wrongly, so a caller keeps one only when it compiles byte-exact, and never
as a best, a near match or a search root. No registry pass, search or other entry point returns them; an older library answers `unknown`.

Which repairs exist, with their lanes, needs and order, is `decomprepair_registry_json(&out_len)`: one JSON array of objects (module, families, needs, order, lanes, archs, directives, sdk, rule, rust_only, params).

**Stacks and threads.** Requests run on the library's own worker threads, each with a 256 MB stack (reserved, committed as used), so
a deeply nested source cannot overflow the caller's thread, and the workers keep their compiled patterns between requests (a
request on a warm worker is several times cheaper than on a cold one). The plain `dispatch` entry points run on the caller's thread
by default (about 2 microseconds a call); `decomprepair_set_stack_mb(n)` with `n > 0` sends them to the same workers too (about
12 microseconds a call).

Measured on a 16-core Mac, small functions (median 146 characters), 1,288 proposals in 176 functions: one request at a time 144
functions/s; one batch call on 16 workers about 1,070 functions/s. The floor of a request is about 14 microseconds. A compile costs
tens of milliseconds, so generation is rarely what limits compiles per second: dedupe with `seen`, and keep every core compiling.

## The search engine: `search::Searcher`

`propose` gives every candidate for one source; the loop that decides which to compile next, what to build on, and when to stop is the
deep permuter's strategy, and `search` is that strategy as a state machine the caller drives. The library still never compiles or
judges: the caller compiles each candidate, scores it, and reports the score.

```text
searcher = new(config)
while not done:
    batch = next_batch(n)          # as many as there are compile slots; fewer (or none) while it needs reports
    compile and judge each; report(id, score, matched)   # score: instruction difference, lower is better, none = did not compile
best_source(), handoff(), stats()
```

**Contract.** Every candidate handed out must be reported (a candidate that was abandoned is reported with no score): the search
waits for the reports of the source it is working on before it starts on another, and an unreported candidate is waited for forever.
The same configuration and the same reports always give the same candidates in the same order. The library reads no clock: the
configuration's `minutes_hint` is advisory and the caller stops the search when its time is up.

**Configuration** (`search::Config::from_json`; JSON object): `source`, `name` (required); `header`, `arch`, `asm`, `flags`, `callees`,
`language`, `int_bits` as for `propose`; `words` (`{symbol: 32-bit word}` of the function's float constants) and `tables` (the target's
jump tables, `[[low, [targets]]]`) as for the declared repairs; `seed`; `max_candidates` (default 2,000); `minutes_hint`;
`lanes` (default all but `line_groups`); `profile` (`default`, or `all_repairs`: no random rewrites, no limit but 100,000,000, every
family before any family's second child); `stalled_passes` (earlier passes that left the function unimproved: the pair search is
wider by half a pass's width each, at most four); `baseline_score` (the score of `source` when the caller already knows it: without it
the first candidate is `source` itself, family `baseline`); `shard` (`[index, count]`: of several searches on one function, this one
tries only the candidates whose id is `index` modulo `count`).

**What it does, in order.** The baseline; then for the current source every candidate from the `propose` families, the declared repairs
of the draft, beam and local lanes and the permuter's list of explicit local calls (lane `local` and `registry`), one per family in turn
(`round_robin`) with the finite target-backed families first (`guarded_first`); a candidate that beats the best becomes the new
source, the search starts again on it and the budget is granted again (the candidates spent reaching it are added back); one that
compiled and did not improve is offered to a frontier of six alternatives (the numeric best plus one of a different layout). After
the first 150 singles of a source are judged, the best from different families are composed in pairs (lane `pairs`: a line-level
three-way merge, 30 singles, three per family, 120 pairs, and the second family's repair asked again on the first three). A source whose
candidates are used up is followed by up to three retained alternatives, then by the score-neutral pass (lane `plateau`: from every
state that improved, children of the same score are expanded for up to three levels, one per family first, 240 candidates at most);
another round on the best source follows when a round improved it. A chain of four repairs is not expanded further.

**Hand-off.** The permuter's random C rewriter and `LineGroups` need a C parser, which this library does not have. The lanes `random` and
`line_groups` are therefore named in `handoff()` (and the answer's `handoff`) when the search ends without a match: run them on
`best_source()` with `stats().handoff_budget` candidates. When `random` is on, the last quarter of the budget (at most 64 candidates) is
kept for it. A search that ends with a match hands nothing back.

**Rows.** A report may carry the judge's difference rows of the candidate (`"rows": [[marker, target, candidate], ...]`, the rows the
judge prints: `r` register, `s` stack, `i` operand, `|` replaced, `<` only in the target, `>` only in the candidate, `o` moved). With them
the search reads what the difference says, as the Python does (`src/search_rows.rs`, recorded against the Python in
`tests/golden/search/rows.json` by `tools/gen_rows_golden.py`): the pool is ordered by `repair_ranking.order` and `evidence_priority`
(the families the difference supports go first in each lap), `weak_limits` caps the exploratory families, a candidate that repaired
an original mismatch earns a residual follow-up burst (`residual_followups`), and the frontier keeps the structural slots
(`Frontier.offer`: a recovered frame, a repaired target location, order and register recoveries, a different kind of failure).
The rows of the baseline report are the root's; an improving candidate's become the new root's. A report without rows is as before.

**Order of reports.** Reports are applied in the order the candidates were handed out, and a new candidate is proposed only from the
state after the reports `window` places back (`Config.window`, `"window"` in the JSON: the number of compile slots; default 8). The
candidates are therefore the same whatever order the reports arrive in; `best()` and `stats()` show the reports applied so far (a
full window applies them at once, otherwise the next `next_batch` does).

**Frontier.** With rows (the default; `frontier_rows: false` keeps the numeric beam) the retained alternatives are chosen by the
Python's structural slots, plus the recovered-region slots (`src/search_regions.rs`, the Python's `region_repairs.snapshot/gain/damage`:
a candidate that repaired a block of the target, MIPS control-flow blocks or fixed 16-instruction windows, is kept although its score is
no better; recorded against the Python in `tests/golden/search/rows.json`). The numeric beam's two first slots stay where they were
(`frontier_numeric_first`, default true): rows only add alternatives. The rows' structure tie-break alone put a structurally closer
dead end ahead of an equal-score neutral step and lost a three-repair detour the numeric beam finds (a draft of a one-line function:
0 of 10 runs, against 10 of 10), which the Python search also misses.

**Layout follow-ups.** `"layouts": ["<source>", ...]` (the function's earlier attempts, `layout_frontiers.saved`, at most 32) seeds the
reservoir of layouts to borrow; the lane is `layouts`. A structural child that scored below its parent without becoming the best is
tried again in those layouts (`layout_frontiers.followups`, at most three children, six per round, at the front of the queue).

**Tracing.** `DECOMP_SEARCH_TRACE=<file>` appends one line per decision (each report applied, each improvement, the frontier after each
offer, each detour) to the file. Nothing is read or written without it.

**Output feedback.** With `"feedback": true` (`Config.feedback`, default off; the all-repairs profile never uses it, as in the Python) the
search learns from what each candidate compiled to, as `Feedback.order` does (`src/search_feedback.rs`, recorded against the Python's
`deep_repair_feedback`, `repair_effects` and `repair_diversity` in `tests/golden/search/feedback.json` by `tools/gen_feedback_golden.py`,
which also writes the two tables the twin reads). A report carries `"output": "<token>"`, an opaque fingerprint of the candidate's compiled
code that the search only compares for equality (a candidate with none is unknown, and teaches nothing, exactly as the Python treats
missing evidence). A repair family whose children leave their parent's output unchanged is inert: after three such builds (or two for
the same output) its remaining siblings wait behind the other families, one deferred slot in eight, and nothing is dropped. A family
whose child changed the output and lowered the score (or repaired a block of the target without damaging another) is productive; the
diversity layer prefers measured progress, probes an untried family every fourth slot and, once a parent's output has stalled, moves the
structural families first. The singles and the rest of a source's pool are ordered separately, so the singles still come first. The
answer's `stats` then carries `output_feedback` (`identical`, `changed_improved`, `changed_unimproved`, `changed_unknown_score`,
`unknown`). Older callers that send no `output` are unaffected, and a library without it ignores the key. `DECOMP_SEARCH_TRACE` then also records each ordering (`feedback order N candidates, M moved, first <family>`). Measured on a real N64 project's seven functions where the Python search beat this one (14 runs each way) it changes the order of most of a queue but not one best score or one count of candidates tried; the runs ended at their time or candidate limit, not at the end of their pools, so it stays off by default.

**Not ported.** The sequence lane of `feedback` (`eligible`/`continuation`: it reads the app's `repair_sequences` database), its inert-pair
offer (`inert_pair_search`, which needs `paired_local_repairs`) and `prioritize_siblings` (the all-repairs profile only), the
deep-switch loop (`deep_switch_loop`: MIPS, `gcc-` toolchains with `-g`; it needs `switch_loop_repairs.combine`, which has no Rust twin
yet, and the demo games have no switch loops to check it on), regional pairs, the pair search's row-coverage ranking (off by default
in the Python too), the profile and compiler passes, and saved-draft restarts. The random C rewriter and `LineGroups` need a C parser
and are handed back. The pool of candidates is this library's `propose` families and declared repairs in this library's module order, not
`draft_repairs.variants`' hand-wired order. The three-way merge uses the library's `SequenceMatcher` twin; the helpers
(`round_robin_pairs`, `guarded_first`, `family_first`, `neutral_frontier`, `hunks`, `merge`, `select`, `compose`) are recorded against
the Python in `tests/golden/search/helpers.json` (`tools/gen_search_golden.py`).

**C ABI** (all JSON; free every returned buffer with `decomprepair_free(ptr, out_len)`; the calls run on the library's large-stack workers):

```c
uint8_t *decomprepair_search_new_json(const uint8_t *config, size_t len, size_t *out_len);        // {"handle": N} or {"error": "..."}
uint8_t *decomprepair_search_next_json(size_t handle, size_t n, size_t *out_len);
// {"candidates": [{"id": "<16 hex>", "family", "source", "parent": "<16 hex>"|null}], "done": bool, "handoff": [...], "stats": {...}, "best_source": "..." (only once done)}
uint8_t *decomprepair_search_report_json(size_t handle, const uint8_t *report, size_t len, size_t *out_len);
// report: {"id": "<hex>", "score": int|null, "matched": bool[, "rows": [[marker, target, candidate], ...]][, "output": "<token>"]} or an array of them
// answer: {"done", "best": {"id", "score"}|null, "unknown": <reports for ids not outstanding>, "stats": {...}}
void     decomprepair_search_free(size_t handle);
```

`stats` is `{tested, limit, compile_failed, improvements, frontier_pruned, depth_limit, expansions, generated, phase, best_score, reason,
handoff_budget}`; `reason` is empty while the search runs, then `matched`, `exhausted` or `variant_limit`. The best source's text comes with the answer that
says `done`; before then, keep the sources you were handed (the engine does not repeat them).

## Fence depths: `fence_depths`

For a caller that has the compiler. A one-shot loop (`do { } while (0)`) emits no code and makes the references inside it
count once more in GCC's register allocation order; these three say how deep each statement must stand for every value to
get the target's register. Thumb (agbcc and old_agbcc) only.

- `fence_depths.sites` (source, function): `[(kind, start, end)]`, the places a loop can stand, in the function and the
  `static` helpers it calls; `kind` is `statement`, `test` (an `if`'s condition alone) or `half` (the second half of an `&&`).
- `fence_depths.apply` (source, function, `[[site, depth], ...]`): the source with those loops, or `none`.
- `fence_depths.solve` (function, base, rows, probes, limit): `base` is `[lreg dump, greg dump, assembly]` of the source
  compiled with `-dl -dg -dp`, `rows` the judge's `[mark, target, candidate]` rows, and each probe `[site, lreg, greg,
  assembly]` of the source with that site one deep. Answers `(values, reproduced, [(pseudo, has, wants, operands)], local,
  [(operands still wrong, [(site, depth)])])`, best plan first; `none` when a dump is missing. The caller judges the plans:
  they are predictions.

## Python (ctypes) example

Documentation only; nothing in this repository runs it.

```python
import ctypes, json, sys

lib = ctypes.CDLL({"darwin": "libdecomprepair_core.dylib", "win32": "decomprepair_core.dll"}.get(sys.platform, "libdecomprepair_core.so"))
lib.decomprepair_dispatch_json.restype = ctypes.POINTER(ctypes.c_uint8)
lib.decomprepair_dispatch_json.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.c_char_p, ctypes.c_size_t,
                                           ctypes.POINTER(ctypes.c_size_t)]
lib.decomprepair_free.argtypes = [ctypes.POINTER(ctypes.c_uint8), ctypes.c_size_t]

def enc(v):
    if v is None: return "none"
    if isinstance(v, bool): return "1" if v else "0"
    if isinstance(v, int): return str(v)
    if isinstance(v, str):
        for a, b in (("\\", "\\\\"), ("\t", "\\T"), ("\n", "\\N")):
            v = v.replace(a, b)
        return "u:" + v
    return "[" + ",".join(enc(x) for x in v) + "]"

def call(name, *args):
    n, a = name.encode(), "\t".join(enc(x) for x in args).encode()
    out_len = ctypes.c_size_t(0)
    ptr = lib.decomprepair_dispatch_json(n, len(n), a, len(a), ctypes.byref(out_len))
    if not ptr:
        return None
    try:
        return json.loads(ctypes.string_at(ptr, out_len.value))
    finally:
        lib.decomprepair_free(ptr, out_len.value)
```

Only the three escapes shown are needed when sending text: commas and brackets inside a `u:`
argument are read as written. Results come back as JSON; a tuple is `{"t": [...]}`.

## Rules

`rules.problems` takes a rule as JSON text and answers the list of sentences that say what is wrong (empty when valid);
`ni` for text that is not JSON. `rules.json_repr`, `rules.compile_summary`, `rules.run` (JSON rule, source, name, asm, header)
and `rules.load_files` (folder label, `[[file name, text], ...]`) exist for the differential tests. The command line adds
`decomprepair rules check FILE.json...` and `decomprepair rules list` (folders from `DECOMP_REPAIR_RULES`).
`DECOMP_REPAIR_SHIPPED_RULES` names a folder whose `*.json` files replace the compiled-in shipped rules, keeping their
`builtin:rules/<name>.json` labels: a caller whose built library has the same Rust source as a new release installs that
release by copying its `rules/`. A missing or empty folder leaves the compiled-in rules.

### Explicit preprocessing context for JSON guards

`{"macro_free_context": true}` is an additive, strictly validated `where` guard. Older engines reject the unknown guard. Its registry needs include `header`, `flags` and `preprocessing`. The last is JSON text with exactly `{"complete":true,"predefines":"..."}`: an explicit caller assertion that the macro inventory contains every compiler/environment predefined macro for these actual options. Missing facts, `complete:false`, malformed/partial metadata and unknown keys refuse. An empty header, flags string or complete predefined inventory is allowed only when explicitly supplied. No entry point infers preprocessing completeness from an allowlist of flags.

`Rule::apply_with_context` and `rule_files::run_with_context` take optional complete header, flags and preprocessing inputs. Existing `apply`/`run` signatures remain available and fail closed for this guard. The engine CLI accepts `--header FILE --flags FLAGS --preprocessing FACTS.json`. Existing callers without genuine complete preprocessing metadata remain contained.

The guard refuses used object/function macro names found in source, header or the complete predefined inventory, including macros with stringification or token pasting. Unused header macros are allowed. It also refuses includes, unknown directives, line splices/digraphs/trigraphs, reserved builtin identifiers, inline assembly, known frame introspection builtins and all compiler options outside an explicit code generation allowlist. `-D`, `-U`, preincludes and response files are therefore refused in joined and split forms. It never opens includes or consults the filesystem/environment. Cache keys include source, function name, header, flags and preprocessing metadata. Callers are responsible for supplying the complete actual preprocessing inputs; this is a lexical check for macro invocations in non-directive source/header tokens, not a type, volatility or identifier namespace proof. Conditional directives are not evaluated and cannot establish type equivalence.

The registry accepts `flags` only as a list of strings and passes absent/wrongly typed facts as unknown. It never synthesizes complete preprocessing metadata. The existing application and full CLI callers do not currently collect complete compiler-default inventories, so guarded restoration remains unavailable there. The shipped character-pointer carrier rule remains quarantined; the separate float path also still requires header-aware qualifier/type and scope proofs.
