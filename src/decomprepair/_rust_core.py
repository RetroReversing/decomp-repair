"""In-process bridge to the Rust `decomprepair_core` shared library (optional speed-up).

When `libdecomprepair_core.{dylib,so}` / `decomprepair_core.dll` is built (in `bin/`, beside this file,
or in `rust/target/release/`), `call(name, *args)` runs the Rust twin in-process over a simple C ABI
(`decomprepair_dispatch` / `decomprepair_free`) using raw escaped UTF-8 and falls back to Python
whenever Rust returns `ni` (NotImplemented), panics, or the `.py` source no longer matches its stamped
SHA-256 in `bin/rust-modules.txt`. Set `DECOMP_RUST_CORE=0` to disable.
"""

from __future__ import annotations

import ctypes
import functools
import hashlib
import inspect
import json
import os
import re
import sys
from functools import lru_cache
from pathlib import Path

# Modules whose Rust dispatch expects a different signature or extra closures/callbacks.
SKIP_VARIANTS = frozenset({
    "compiler_shape_repairs",
    "debug_assembler_layout",
    "debug_boundary_repairs",
    "fixed_blend_staging",
    "formatter_repairs",
    "loop_storage_shapes",
    "macro_repairs",
    "measured_byte_loop_key",
    "measured_conditional_call_stage",
    "measured_conditional_flag_owner",
    "measured_global_rebase",
    "measured_kmc_call_stores",
    "measured_loop_count_pointer",
    "measured_saved_global",
    "measured_slot_flip_copy",
    "measured_thread_addresses",
    "measured_zero_record_pairs",
    "phantom_local_repairs",
    "preheader_order_repairs",
    "sentinel_local_repairs",
    "switch_constant_dispatch",
    "unsigned_float_bias",
    "unsigned_shift_repairs",
    "zero_chain_repairs",
})

_RAW_ENC = str.maketrans({
    "\\": "\\\\",
    "\t": "\\T",
    "\n": "\\N",
    ",": "\\C",
    "[": "\\L",
    "]": "\\R",
    "(": "\\P",
    ")": "\\Q",
    "=": "\\E",
    "{": "\\B",
    "}": "\\D",
})
_RAW_DEC_MAP = {
    "\\": "\\",
    "T": "\t",
    "N": "\n",
    "C": ",",
    "L": "[",
    "R": "]",
    "P": "(",
    "Q": ")",
    "E": "=",
    "B": "{",
    "D": "}",
}
_RAW_DEC_RE = re.compile(r"\\(.)")


def library_name() -> str:
    if sys.platform == "darwin":
        return "libdecomprepair_core.dylib"
    if sys.platform == "win32":
        return "decomprepair_core.dll"
    return "libdecomprepair_core.so"


def _find_library() -> Path | None:
    name = library_name()
    here = Path(__file__).resolve().parent
    for candidate in (here / "bin" / name, here / name, here.parents[1] / "rust" / "target" / "release" / name):
        if candidate.is_file():
            return candidate
    return None


@lru_cache(maxsize=1)
def _manifest(folder: Path | None = None) -> dict[str, str]:
    here = folder or Path(__file__).resolve().parent
    path = here / "bin" / "rust-modules.txt"
    try:
        lines = path.read_text(encoding="ascii").splitlines()
    except OSError:
        return {}
    return dict(line.split(" ", 1) for line in lines if " " in line)


def is_current(module_name: str, package: Path | None = None) -> bool:
    """True when `module_name.py` matches the SHA-256 stamped in `bin/rust-modules.txt`."""
    stamps = _manifest(package)
    expected = stamps.get(module_name)
    if not expected:
        return False
    folder = package or Path(__file__).resolve().parent
    py_path = folder / f"{module_name}.py"
    try:
        return hashlib.sha256(py_path.read_bytes()).hexdigest() == expected
    except OSError:
        return False


@lru_cache(maxsize=1)
def _lib():
    if os.environ.get("DECOMP_RUST_CORE") == "0":
        return None
    path = _find_library()
    if path is None:
        return None
    try:
        lib = ctypes.CDLL(str(path))
        dispatch = lib.decomprepair_dispatch
        free = lib.decomprepair_free
    except (OSError, AttributeError):
        return None
    argtypes = [
        ctypes.c_char_p,
        ctypes.c_size_t,
        ctypes.c_char_p,
        ctypes.c_size_t,
        ctypes.POINTER(ctypes.c_size_t),
    ]
    dispatch.argtypes = argtypes
    dispatch.restype = ctypes.c_void_p
    scan_dispatch = getattr(lib, "decomprepair_scan_dispatch", None)
    if scan_dispatch is not None:
        scan_dispatch.argtypes = argtypes
        scan_dispatch.restype = ctypes.c_void_p
    # A library that answers in JSON is read by the C `json` module instead of the character-by-character decoder below,
    # which took ten times as long as the Rust call on a large result. Older libraries keep the old wire and decoder.
    json_dispatch = getattr(lib, "decomprepair_dispatch_json", None)
    if json_dispatch is not None:
        json_dispatch.argtypes = argtypes
        json_dispatch.restype = ctypes.c_void_p
        dispatch = json_dispatch
        json_scan = getattr(lib, "decomprepair_scan_dispatch_json", None)
        if json_scan is not None:
            json_scan.argtypes = argtypes
            json_scan.restype = ctypes.c_void_p
            scan_dispatch = json_scan
        _wire["json"] = True
    free.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
    free.restype = None
    return dispatch, scan_dispatch, free


_wire = {"json": False}  # set by `_lib` when the library answers in JSON


def _tuple(obj: dict):
    """`json` object hook: Rust writes a tuple as `{"t": [...]}`, and no list or string becomes an object."""
    return tuple(obj["t"])


def available() -> bool:
    return _lib() is not None


def _unhexs(s: str) -> str:
    if s == "-":
        return ""
    return "".join(chr(int(h, 16)) for h in s.split("."))


def _unescape_utf8(raw: str) -> str:
    if "\\" not in raw:
        return raw
    return _RAW_DEC_RE.sub(lambda m: _RAW_DEC_MAP.get(m.group(1), "\\" + m.group(1)), raw)


_ESCAPE_REST = tuple((chr(k), v) for k, v in _RAW_ENC.items() if k != ord("\\"))


@lru_cache(maxsize=512)
def _escape(text: str) -> str:
    """`text` with the characters the wire reserves escaped. `str.translate` with a dict raises and drops a `KeyError` for every
    distinct character it leaves alone (tens of them a call), so this replaces only what is present, and remembers the answer:
    the same source goes to many modules in a row."""
    if "\\" in text:
        text = text.replace("\\", "\\\\")
    for char, escaped in _ESCAPE_REST:
        if char in text:
            text = text.replace(char, escaped)
    return text


def _enc(a) -> str:
    if a is None:
        return "none"
    if isinstance(a, bool):
        return "1" if a else "0"
    if isinstance(a, int):
        return str(a)
    if isinstance(a, str):
        return "u:" + _escape(a)
    if isinstance(a, (bytes, bytearray)):
        return "[" + ",".join(str(x) for x in a) + "]"
    if isinstance(a, (list, tuple)):
        return "[" + ",".join(_enc(x) for x in a) + "]"
    if isinstance(a, dict):
        return "[" + ",".join("[" + _enc(k) + "," + _enc(v) + "]" for k, v in a.items()) + "]"
    if isinstance(a, (set, frozenset)):
        return _enc(sorted(a))
    raise TypeError(type(a))


def _split_items(inner: str) -> list[str]:
    if not inner:
        return []
    out, depth, start = [], 0, 0
    for i, c in enumerate(inner):
        if c in "[(":
            depth += 1
        elif c in "])":
            depth -= 1
        elif c == "," and depth == 0:
            out.append(inner[start:i])
            start = i + 1
    out.append(inner[start:])
    return out


def _dec(raw: str, top: bool = True):
    if raw == "none":
        return None
    if raw.startswith("u:"):
        return _unescape_utf8(raw[2:])
    if raw.startswith("s:"):
        return _unhexs(raw[2:])
    if raw.startswith("b:"):
        return raw[2:] == "1"
    if raw.startswith("i:"):
        return int(raw[2:])
    if raw.startswith("[") and raw.endswith("]"):
        return [_dec(item, False) for item in _split_items(raw[1:-1])]
    if raw.startswith("(") and raw.endswith(")"):
        return tuple(_dec(item, False) for item in _split_items(raw[1:-1]))
    if not top:
        return int(raw)
    raise ValueError(f"unexpected rust response: {raw[:80]}")


def _call_fn(fn, free, name: str, args: tuple):
    try:
        payload = "\t".join(_enc(a) for a in args).encode("utf-8")
    except TypeError:
        return NotImplemented
    name_b = name.encode("utf-8")
    out_len = ctypes.c_size_t(0)
    ptr = fn(name_b, len(name_b), payload, len(payload), ctypes.byref(out_len))
    if not ptr:
        return NotImplemented
    try:
        raw = ctypes.string_at(ptr, out_len.value).decode("utf-8")
    finally:
        free(ptr, out_len.value)
    if raw == "ni":
        return NotImplemented
    if _wire["json"]:
        return json.loads(raw, object_hook=_tuple)
    return _dec(raw)


def call(name: str, *args):
    """Call `name` in the Rust cdylib, or return `NotImplemented`."""
    loaded = _lib()
    if loaded is None:
        return NotImplemented
    dispatch, _scan_dispatch, free = loaded
    return _call_fn(dispatch, free, name, args)


def scan_call(name: str, *args):
    """Call a `_scan` kernel by `name` in the Rust cdylib, or return `NotImplemented`."""
    loaded = _lib()
    if loaded is None:
        return NotImplemented
    _dispatch, scan_dispatch, free = loaded
    if scan_dispatch is None:
        return NotImplemented
    return _call_fn(scan_dispatch, free, name, args)


def wrap_variants(module_name: str, func):
    """Return a wrapper around `func` that tries Rust `<module_name>.variants` first."""
    if not available() or module_name in SKIP_VARIANTS or not is_current(module_name):
        return func
    sig = inspect.signature(func)
    params = list(sig.parameters.values())
    if any(p.kind not in (p.POSITIONAL_ONLY, p.POSITIONAL_OR_KEYWORD) for p in params):
        return func
    rust_name = f"{module_name}.variants"

    @functools.wraps(func)
    def wrapper(*args, **kwargs):
        if os.environ.get("DECOMP_RUST_CORE") == "0":
            return func(*args, **kwargs)
        bound = sig.bind(*args, **kwargs)
        bound.apply_defaults()
        res = call(rust_name, *bound.args)
        if res is not NotImplemented:
            return res
        return func(*args, **kwargs)

    return wrapper


def _make_rust_only_variants(module_name: str, needs: tuple[str, ...]):
    rust_name = f"{module_name}.variants"

    def variants(*args, **kwargs):
        if os.environ.get("DECOMP_RUST_CORE") == "0":
            return []
        ordered = list(args)
        for key in needs[len(ordered):]:
            if key in kwargs:
                ordered.append(kwargs[key])
            else:
                ordered.append("" if key in ("header", "arch", "asm", "callees") else () if key in ("flags", "tables") else {})
        res = call(rust_name, *ordered)
        return [] if res is NotImplemented else res

    variants.__name__ = "variants"
    variants.__qualname__ = f"{module_name}.variants"
    variants.__module__ = f"decomprepair.{module_name}"
    return variants


def rust_only_repairs() -> list[dict]:
    """Return registry declarations for Rust-only repair modules (no Python `.py` twin)."""
    if not available():
        return []
    raw = call("__registry__.rust_only")
    if raw is NotImplemented or not isinstance(raw, list):
        return []
    out = []
    for item in raw:
        module, families, needs, order, lanes, archs, directives, sdk = item
        needs_t = tuple(needs)
        out.append({
            "module": module,
            "families": tuple(families),
            "needs": needs_t,
            "order": int(order),
            "lanes": tuple(lanes),
            "archs": tuple(archs),
            "directives": bool(directives),
            "sdk": bool(sdk),
            "variants": _make_rust_only_variants(module, needs_t),
        })
    return out
