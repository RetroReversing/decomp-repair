"""Differential test of the Rust module twins (rust/src/modules/) against the Python modules, on random C-like text.
Run: cargo build --release in rust/, then  python tests/module_diff.py [cases-per-function] [function-substring]

Each ported module has a generator file tests/modgen/<module>.py with `FUNCTIONS = {"module.function": generator}`; a generator
takes a `random.Random` and returns the argument list (ints, bools, str, lists of those; encodings in rust/src/modules/fmt.rs).
The Python answer is encoded in the same spellings and compared with the Rust line. `ni` from Rust (keep the Python) is
accepted and counted: it must be rare, and only for arguments the Python reads in its own way."""
import importlib
import pkgutil
import random
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "src"))
sys.path.insert(0, str(ROOT / "tests"))
RUNNER = ROOT / "rust" / "target" / "release" / "moddiff"


def hexs(s):
    return ".".join(f"{ord(c):x}" for c in s) or "-"


def enc(a):
    if a is None:
        return "none"
    if isinstance(a, bool):
        return "1" if a else "0"
    if isinstance(a, int):
        return str(a)
    if isinstance(a, str):
        return hexs(a)
    if isinstance(a, (bytes, bytearray)):
        return "[" + ",".join(str(x) for x in a) + "]"
    if isinstance(a, (list, tuple)):
        return "[" + ",".join(enc(x) for x in a) + "]"
    if isinstance(a, dict):  # a mapping travels as a list of [key, value] pairs, in insertion order
        return "[" + ",".join("[" + enc(k) + "," + enc(v) + "]" for k, v in a.items()) + "]"
    if isinstance(a, (set, frozenset)):  # a set is its sorted items
        return enc(sorted(a))
    raise TypeError(a)


def fmt(v, top=True):
    """The answer in fmt.rs's spellings: ints are `i:N` at top level and bare inside lists and tuples."""
    if v is NotImplemented:
        return "ni"
    if v is None:
        return "none"
    if isinstance(v, bool):
        return f"b:{int(v)}"
    if isinstance(v, int):
        return f"i:{v}" if top else str(v)
    if isinstance(v, str):
        return "s:" + hexs(v)
    if isinstance(v, list):
        return "[" + ",".join(fmt(x, False) for x in v) + "]"
    if isinstance(v, tuple):
        return "(" + ",".join(fmt(x, False) for x in v) + ")"
    if isinstance(v, dict):  # a mapping is a list of [key, value] pairs, in insertion order
        return "[" + ",".join("[" + fmt(k, False) + "," + fmt(x, False) + "]" for k, x in v.items()) + "]"
    if isinstance(v, (set, frozenset)):
        return fmt(sorted(v), top)
    raise TypeError(v)


import golden_dump  # noqa: E402  (with GOLDEN_OUT set, keeps agreeing cases for the pure-Rust tests)


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 2000
    only = sys.argv[2] if len(sys.argv) > 2 else ""
    rng = random.Random(3)
    bad = 0
    functions = {}
    wrappers = {}  # a generator file may give `WRAPPERS = {"module.function": callable}` for a keyword-only signature
    import modgen
    for info in pkgutil.iter_modules(modgen.__path__):
        if info.name not in ("common",):
            gm = importlib.import_module("modgen." + info.name)
            functions.update(gm.FUNCTIONS)
            wrappers.update(getattr(gm, "WRAPPERS", {}))
    for name, gen in sorted(functions.items()):
        if only not in name:
            continue
        mod, fn = name.split(".")
        # A generator may carry `.python`, or its file `WRAPPERS[name]`: a callable that runs the real function (keyword-only
        # arguments, bytes, dict results) and returns what the Rust answers with.
        py = wrappers.get(name) or getattr(gen, "python", None) or getattr(importlib.import_module("decomprepair." + mod), fn)
        cases = [gen(rng) for _ in range(count)]
        lines = "".join(name + "".join("\t" + enc(a) for a in c) + "\n" for c in cases)
        got = subprocess.run([RUNNER], input=lines, capture_output=True, text=True, timeout=600)
        if got.returncode:
            print(name, "runner failed:", got.stderr[-300:])
            bad += 1
            continue
        wrong = left = 0
        for c, a, line in zip(cases, got.stdout.split("\n"), lines.split("\n")):
            if a == "ni":
                left += 1
                try:
                    fmt(py(*c))
                except Exception:  # the Python raises too: a case the pure-Rust tests keep
                    golden_dump.offer("modules", name, mod, line, "ni", "raises")
                continue
            try:
                want = fmt(py(*c))
            except Exception as exc:  # the Python raises: the Rust must have handed over ("ni"), which it did not
                want = "raises " + type(exc).__name__
            if want != a:
                wrong += 1
                if wrong <= 3:
                    print(f"  {name}{tuple(c)!r}: python {want} rust {a}")
            else:
                golden_dump.offer("modules", name, mod, line, a, "fire" if golden_dump.firing(a) else "idle")
        print(f"{name}: {count - wrong - left}/{count - left} agree ({left} left to Python)"
              + ("   <-- EVERY CASE HANDED BACK: a missing dispatch arm?" if left == count else ""))
        bad += bool(wrong)
    sys.exit(1 if bad else 0)


main()
