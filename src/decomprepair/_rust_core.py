"""In-process bridge to the Rust `decomprepair_core` shared library (optional speed-up).

When `libdecomprepair_core.{dylib,so}` / `decomprepair_core.dll` is built (beside this file or in
`rust/target/release/`), `call(name, *args)` runs the Rust twin in-process over a simple C ABI
(`decomprepair_dispatch` / `decomprepair_free`) and falls back to Python whenever Rust returns `ni`
(NotImplemented) or panics. Set `DECOMP_RUST_CORE=0` to disable.
"""

from __future__ import annotations

import ctypes
import functools
import inspect
import os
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


def library_name() -> str:
    if sys.platform == "darwin":
        return "libdecomprepair_core.dylib"
    if sys.platform == "win32":
        return "decomprepair_core.dll"
    return "libdecomprepair_core.so"


def _find_library() -> Path | None:
    name = library_name()
    here = Path(__file__).resolve().parent
    for candidate in (here / name, here.parents[1] / "rust" / "target" / "release" / name):
        if candidate.is_file():
            return candidate
    return None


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
    dispatch.argtypes = [
        ctypes.c_char_p,
        ctypes.c_size_t,
        ctypes.c_char_p,
        ctypes.c_size_t,
        ctypes.POINTER(ctypes.c_size_t),
    ]
    dispatch.restype = ctypes.c_void_p
    free.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
    free.restype = None
    return dispatch, free


def available() -> bool:
    return _lib() is not None


def _hexs(s: str) -> str:
    return ".".join(f"{ord(c):x}" for c in s) or "-"


def _unhexs(s: str) -> str:
    if s == "-":
        return ""
    return "".join(chr(int(h, 16)) for h in s.split("."))


def _enc(a) -> str:
    if a is None:
        return "none"
    if isinstance(a, bool):
        return "1" if a else "0"
    if isinstance(a, int):
        return str(a)
    if isinstance(a, str):
        return _hexs(a)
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


def call(name: str, *args):
    """Call `name` in the Rust cdylib, or return `NotImplemented`."""
    loaded = _lib()
    if loaded is None:
        return NotImplemented
    dispatch, free = loaded
    try:
        payload = "\t".join(_enc(a) for a in args).encode("utf-8")
    except TypeError:
        return NotImplemented
    name_b = name.encode("utf-8")
    out_len = ctypes.c_size_t(0)
    ptr = dispatch(name_b, len(name_b), payload, len(payload), ctypes.byref(out_len))
    if not ptr:
        return NotImplemented
    try:
        raw = ctypes.string_at(ptr, out_len.value).decode("utf-8")
    finally:
        free(ptr, out_len.value)
    if raw == "ni":
        return NotImplemented
    return _dec(raw)


def wrap_variants(module_name: str, func):
    """Return a wrapper around `func` that tries Rust `<module_name>.variants` first."""
    if not available() or module_name in SKIP_VARIANTS:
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
