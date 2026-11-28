"""Differential test: the Rust core (rust/src/bin/diff.rs) against the Cython kernels on random text.

Run with the Cython kernels built (`python src/decomprepair/native_build.py`) and the runner built
(`cargo build --release` in rust/):  python tests/rust_diff.py [cases-per-kernel]
Every answer, and every "use the Python twin" verdict, must match."""
import random
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "src"))
from decomprepair import _scan  # noqa: E402

ALPHABET = list("(){}[];,&& \t\n=abx0") + ["é", "→", "\x1c", "　"]
RUNNER = ROOT / "rust" / "target" / "release" / "diff"


def enc(v):
    if isinstance(v, bool):
        return "1" if v else "0"
    if isinstance(v, int):
        return str(v)
    return ".".join(f"{ord(c):x}" for c in v) or "-"


def fmt(v):
    if v is NotImplemented:
        return "ni"
    if v is None:
        return "none"
    if isinstance(v, bool):
        return str(int(v))
    if isinstance(v, int):
        return f"i:{v}"
    if isinstance(v, str):
        return "s:" + (".".join(f"{ord(c):x}" for c in v) or "-")
    if isinstance(v, list):
        return "[" + ",".join(str(int(x)) if isinstance(x, (int, bool)) else fmt(x) for x in v) + "]"
    if isinstance(v, tuple):
        return "(" + ",".join(fmt(x) if not isinstance(x, int) else str(x) for x in v) + ")"
    if isinstance(v, dict):
        return "[" + ",".join(f"({k},{x})" for k, x in v.items()) + "]"
    raise TypeError(v)


BR = [("(", ")"), ("{", "}"), ("[", "]"), ("((", ")"), ("(", "("), ("", ")")]


def gen(rng, name):
    n = rng.randint(0, 30)
    text = "".join(rng.choice(ALPHABET) for _ in range(n))
    pos = lambda: rng.randint(-1, n + 1)
    inb = lambda: rng.randint(0, n)
    lo, hi = sorted((inb(), inb()))
    pair = rng.choice(BR)
    chars = lambda: "".join(rng.sample("({[)}]", rng.randint(0, 3)))
    spec = {
        "close": [pos(), *pair], "c_close": [pos(), *pair], "c_enclosing_block": [rng.randint(0, n + 1), rng.randint(-1, n)],
        "c_header_before": [rng.randint(0, n)], "brace_depths": [lo, hi], "top_split": [lo, hi, rng.choice(",; ")],
        "boundaries": [], "brace_balance": [lo, hi], "next_argument": [pos()],
        "close_if": [pos(), *pair], "close_every": [pos(), *pair, rng.random() < .5], "close_if_past": [pos(), *pair],
        "enclosing_end": [pos(), inb()], "open_if": [rng.randint(-1, n - 1), *pair], "open_every": [rng.randint(-1, n - 1), *pair],
        "enclosing_open": [rng.randint(0, n + 1), rng.randint(-1, n)],
        "statement_end": [pos(), inb(), chars()[:3], chars()[:3], rng.random() < .5, rng.random() < .5],
        "last_statement_start": [hi, lo - 1], "split_statements": [lo, hi], "segments": [lo, hi],
        "argument_spans": [lo, hi], "top_level_flags": [pos()], "top_statements": [lo, hi],
        "split_top": [rng.choice(["&&", ",", ";", "", "x"]), rng.random() < .5], "statements_mixed": [lo, hi],
        "paren_depth_table": [lo, hi], "conjuncts": [lo, hi], "statement_start_before": [rng.randint(0, n + 1), rng.randint(-2, n)],
    }[name]
    return text, spec


def cython(name, text, args):
    fn = getattr(_scan, name)
    if name in ("close_if", "close_every", "close_if_past", "enclosing_end", "open_if", "open_every", "enclosing_open",
                "statement_end"):
        args = [*args, None]
        if name == "close_every":
            args = [args[0], args[1], args[2], args[3], args[4], None] if False else args
    try:
        if name == "close_every":
            # (text, start, left, right, past, miss)
            return fn(text, *args)
        if name == "statement_end":
            start, limit, opens, closes, past, stop_neg, miss = args
            return fn(text, start, limit, opens, closes, past, stop_neg, miss)
        return fn(text, *args)
    except TypeError as exc:  # the twin hook is unset in this process: the kernel handed over to it
        if "NoneType" in str(exc):
            return NotImplemented
        raise


def main():
    cases = int(sys.argv[1]) if len(sys.argv) > 1 else 20000
    rng = random.Random(1)
    body = open(__file__).read().split("spec = {")[1].split("}[name]")[0]
    names = __import__("re").findall(r'"(\w+)": \[', body)
    bad = 0
    for name in dict.fromkeys(names):
        rows = [gen(rng, name) for _ in range(cases)]
        lines = [f"{name}\t{enc(t)}" + "".join("\t" + enc(a) for a in args) for t, args in rows]
        got = subprocess.run([RUNNER], input="\n".join(lines) + "\n", capture_output=True, text=True)
        if got.returncode:
            print(name, "runner failed:", got.stderr[-300:])
            bad += 1
            continue
        answers = got.stdout.split("\n")
        wrong = 0
        for (t, args), a in zip(rows, answers):
            want = fmt(cython(name, t, args)) if name != "close" else fmt(cython(name, t, args))
            if want != a:
                wrong += 1
                if wrong <= 3:
                    print(f"  {name}({t!r}, {args}): cython {want} rust {a}")
        print(f"{name}: {cases - wrong}/{cases} agree")
        bad += bool(wrong)
    sys.exit(1 if bad else 0)


main()
