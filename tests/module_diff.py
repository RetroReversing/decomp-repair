"""Differential test of the Rust module twins (rust/src/modules/) against the Python modules, on random C-like text.
Run: cargo build --release in rust/, then  python tests/module_diff.py [cases-per-function] [function-substring]
Each function has a generator below; add one with every module that is ported. `ni` from Rust (leave it to the Python)
is accepted only where the Python reads the arguments in its own way, and is counted."""
import importlib
import random
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "src"))
RUNNER = ROOT / "rust" / "target" / "release" / "moddiff"

NAMES = ["x", "y", "i", "val", "f32", "p"]
TYPES = ["int", "f32", "f64", "u8", "const int", "unsigned int", "struct S", "void"]
STMTS = ["{n} = 1;", "{t} {n};", "{t} *{n};", "{t} {n} = 0;", "f32 {n};", "a.{n} = 2;", "p->{n} = {m};", "{t} {m}, {n};",
         "{t} {m}, *{n} = 0;", "{n} * {m};", "  f32   {n} ;", "foo({n});", "if ({n}) {{ {t} {m}; }}", "{n}[0] = 1;", "x = {n}.y;",
         "return {n};", "for (;;) {{ f32 {n}; }}", "{t} {m}[4], {n};", "// {t} {n};"]


def hexs(s):
    return ".".join(f"{ord(c):x}" for c in s) or "-"


def body(rng):
    lines = []
    for _ in range(rng.randint(0, 6)):
        lines.append(rng.choice(STMTS).format(n=rng.choice(NAMES), m=rng.choice(NAMES), t=rng.choice(TYPES)))
    sep = rng.choice(["\n", "\n  ", " ", ";\n"])
    return sep.join(lines)


def gen_unshadowed(rng):
    text = "void fn() {" + rng.choice(["\n", ""]) + body(rng) + rng.choice(["\n", ""]) + "}"
    opening = text.index("{")
    end = len(text) - 1 if rng.random() < .9 else rng.randint(0, len(text))
    names = rng.sample(NAMES, rng.randint(0, 3)) + ([""] if rng.random() < .05 else [])
    return [text, opening, end, *names]


FUNCTIONS = {"float_local_safety.unshadowed": gen_unshadowed}


def enc(a):
    return str(a) if isinstance(a, int) else hexs(a)


def fmt(v):
    if v is NotImplemented:
        return "ni"
    if isinstance(v, bool):
        return f"b:{int(v)}"
    raise TypeError(v)


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 2000
    only = sys.argv[2] if len(sys.argv) > 2 else ""
    rng = random.Random(3)
    bad = 0
    for name, gen in FUNCTIONS.items():
        if only not in name:
            continue
        mod, fn = name.split(".")
        py = getattr(importlib.import_module("decomprepair." + mod), fn)
        cases = [gen(rng) for _ in range(count)]
        lines = "".join(name + "".join("\t" + enc(a) for a in c) + "\n" for c in cases)
        got = subprocess.run([RUNNER], input=lines, capture_output=True, text=True, timeout=300)
        if got.returncode:
            print(name, "runner failed:", got.stderr[-300:])
            bad += 1
            continue
        answers = got.stdout.split("\n")
        wrong = left = 0
        for c, a in zip(cases, answers):
            if a == "ni":
                left += 1
                continue
            want = fmt(py(*c))
            if want != a:
                wrong += 1
                if wrong <= 3:
                    print(f"  {name}{tuple(c)!r}: python {want} rust {a}")
        print(f"{name}: {count - wrong - left}/{count - left} agree ({left} left to Python)")
        bad += bool(wrong)
    sys.exit(1 if bad else 0)


main()
