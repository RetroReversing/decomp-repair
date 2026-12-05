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
answer that is not in the wire format give no result (a null pointer from the ABI, `null` from the CLI).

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
```

- `name` and `args` are UTF-8 (`args` the tab-joined encoded arguments; null or length 0 means none).
- The result is a newly allocated UTF-8 buffer whose length is written to `*out_len`, or null when there is no
  result (`*out_len` is 0). `out_len` and `name` must not be null.
- Free every non-null result with `decomprepair_free(ptr, len)`; never with `free`.
- Panics are caught inside the call and give null. The raw-text escape mode is set per call on the calling thread.
- `decomprepair_dispatch` takes a `module.function` name; `decomprepair_scan_dispatch` a kernel name. The `_json`
  forms return JSON instead of the raw wire format.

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

## The registry

`registry::declared()` (Rust) lists every repair with the fields of the Python `registry.declared()`: `needs` are the
`variants` parameters the caller supplies, a subset of `source name header arch asm flags words callees tables`, where
`words`, `callees` and `tables` are optional (the parameter's default is used when the caller has none); `order` (lower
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
