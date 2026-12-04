"""Time Python against the in-process Rust path (the FFI the app uses) on the module_diff generators' inputs.

usage: PYTHONPATH=src:tests python tools/rust_speed.py [cases-per-function] [name-filter]
Prints the total ratio (rust/python; below 1 is faster), the `variants`-only ratio, and the functions that lose the most time."""
import importlib
import os
import pkgutil
import random
import sys
import time

sys.path.insert(0, "tests"); sys.path.insert(0, "src")
os.environ.pop("DECOMP_RUST_CORE", None)
from decomprepair import _rust_core as rc

assert rc.available(), "cdylib not found"
import modgen

N = int(sys.argv[1]) if len(sys.argv) > 1 else 60
only = sys.argv[2] if len(sys.argv) > 2 else ""
functions, wrappers = {}, {}
for info in pkgutil.iter_modules(modgen.__path__):
    if info.name != "common":
        gm = importlib.import_module("modgen." + info.name)
        functions.update(gm.FUNCTIONS); wrappers.update(getattr(gm, "WRAPPERS", {}))
rng = random.Random(7)
rows = []
for name, gen in sorted(functions.items()):
    if only not in name: continue
    mod, fn = name.split(".")
    py = wrappers.get(name) or getattr(gen, "python", None) or getattr(importlib.import_module("decomprepair." + mod), fn)
    cases = [gen(rng) for _ in range(N)]
    tp = tr = 0.0; n = 0
    for c in cases:
        os.environ["DECOMP_RUST_CORE"] = "0"
        t = time.perf_counter()
        try: py(*c)
        except Exception: continue
        dp = time.perf_counter() - t
        os.environ.pop("DECOMP_RUST_CORE", None)
        t = time.perf_counter(); r = rc.call(name, *c); dr = time.perf_counter() - t
        if r is NotImplemented: continue
        tp += dp; tr += dr; n += 1
    if n: rows.append((name, n, tp / n * 1e3, tr / n * 1e3))
rows.sort(key=lambda r: (r[3]-r[2])*r[1], reverse=True)
sp = sum(r[2] * r[1] for r in rows); sr = sum(r[3] * r[1] for r in rows)
print(f"{len(rows)} functions; total python {sp:.0f} ms, rust {sr:.0f} ms, ratio {sr/sp:.2f}x")
slower = [r for r in rows if r[3] > r[2]]
print(f"rust slower on {len(slower)} of {len(rows)}")
v=[r for r in rows if r[0].endswith(".variants")]
sv=sum(r[2]*r[1] for r in v); rv=sum(r[3]*r[1] for r in v)
print(f"variants only: {len(v)} fns, python {sv:.0f} ms, rust {rv:.0f} ms, ratio {rv/sv:.2f}x; median per-call ratio {sorted(r[3]/max(r[2],1e-9) for r in v)[len(v)//2]:.1f}x")
for name, n, p, r in rows[:30]:
    print(f"  {name:55s} py {p:8.3f} ms  rust {r:8.3f} ms  x{r/max(p,1e-9):5.1f}")
