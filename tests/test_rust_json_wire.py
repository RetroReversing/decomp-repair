"""The JSON answer the FFI gives (read with the C `json` module) equals the legacy wire answer (read by `_rust_core._dec`),
list-versus-tuple included, for every generator's inputs."""
import ctypes
import importlib
import os
import pkgutil
import random
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent))
os.environ.pop("DECOMP_RUST_CORE", None)
from decomprepair import _rust_core as rc  # noqa: E402

pytestmark = pytest.mark.skipif(not rc.available() or not rc._wire["json"], reason="needs the Rust library with the JSON entry points")


def same(a, b):
    if type(a) is not type(b):
        return False
    if isinstance(a, (list, tuple)):
        return len(a) == len(b) and all(same(x, y) for x, y in zip(a, b))
    return a == b


def test_json_wire_matches_legacy_wire():
    import modgen

    lib = ctypes.CDLL(str(rc._find_library()))
    legacy, free = lib.decomprepair_dispatch, lib.decomprepair_free
    legacy.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.c_char_p, ctypes.c_size_t, ctypes.POINTER(ctypes.c_size_t)]
    legacy.restype = ctypes.c_void_p
    free.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
    free.restype = None

    def old(name, args):
        payload = "\t".join(rc._enc(a) for a in args).encode()
        nb, out = name.encode(), ctypes.c_size_t(0)
        ptr = legacy(nb, len(nb), payload, len(payload), ctypes.byref(out))
        if not ptr:
            return NotImplemented
        raw = ctypes.string_at(ptr, out.value).decode()
        free(ptr, out.value)
        return rc._dec(raw)

    rng = random.Random(11)
    compared = 0
    for info in pkgutil.iter_modules(modgen.__path__):
        if info.name == "common":
            continue
        for name, gen in importlib.import_module("modgen." + info.name).FUNCTIONS.items():
            for _ in range(3):
                case = gen(rng)
                want, got = old(name, case), rc.call(name, *case)
                if want is NotImplemented and got is NotImplemented:
                    continue
                compared += 1
                assert same(want, got), (name, repr(want)[:200], repr(got)[:200])
    assert compared > 1000
