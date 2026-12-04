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
import re  # noqa: E402

from decomprepair import _scan  # noqa: E402

# c_scan's regexes, copied here: importing c_scan would also hand every kernel its Python twin, and the test wants the
# kernels' own "use the twin" verdicts.
_LOOP = re.compile(r'(?:\b(?:for|while)\s*\(.*\)|\bdo)\s*$', re.S)
_scan.header_opens_loop = lambda header, word: bool(_LOOP.search(header)) or (
    word == 'break' and bool(re.search(r'\bswitch\s*\(.*\)$', header, re.S)))

ALPHABET = list("(){}[];,&& \t\n=abx0+-*|") + ["else", "while", "els", "for(", "do", "switch (", "break", "continue", "for (;;)", "while(x)"] + ["é", "→", "\x1c", "　"]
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
        return "(" + ",".join(str(x) if isinstance(x, int) else fmt(x) for x in v) + ")"
    if isinstance(v, set):
        return fmt(sorted(v))
    if isinstance(v, dict):
        return "[" + ",".join(f"({k},{x})" for k, x in v.items()) + "]"
    raise TypeError(v)


BR = [("(", ")"), ("{", "}"), ("[", "]"), ("((", ")"), ("(", "("), ("", ")")]


def gen(rng, name):
    n = rng.randint(0, 30)
    text = "".join(rng.choice(ALPHABET) for _ in range(n))
    if name == "unwrap_parens" and rng.random() < .8:  # rarely starts with "(" otherwise
        k = rng.randint(1, 3)
        text = " " * rng.randint(0, 2) + "(" * k + text + ")" * rng.randint(1, 3) + " " * rng.randint(0, 2)
        n = len(text)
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
        "unmatched_close": [pos(), *pair], "unwrap_parens": [], "close_pairs": [pos(), chars()[:3], chars()[:3], rng.random() < .5, rng.random() < .5],
        "brace_groups": [lo, hi], "last_operand": [rng.choice(["&&", ",", "+", "", "x"])],
        "open_if_floor": [rng.randint(-1, n - 1), rng.randint(-1, n), *pair], "simple_statement_end": [pos()],
        "statement_end_nonpositive": [lo, hi], "index_end": [pos()], "top_plus": [lo, hi], "split_args_paren": [lo, hi],
        "argument_spans_all": [lo, hi], "sum_operands": [lo, hi], "first_top": [lo, hi, rng.choice(",; =")],
        "top_level_equal": [], "arm_end": [pos()], "and_cuts": [], "depth_text": [lo, hi],
        "left_boundary": [rng.randint(0, n), rng.randint(0, n)], "right_boundary": [rng.randint(0, n), rng.randint(0, n + 1)],
        "blocks_two_deep": [lo, hi], "macro_arguments": [pos()], "brace_pairs_strict": [lo, hi], "block_pairs": [lo, hi],
        "open_stack": [lo, hi], "top_plus_index": [], "line_starts_at_depth_one": [], "statements_brace_reset": [lo, hi],
        "split_spaced_operator": [rng.choice(["&&", "+", " + ", "=", ""])], "call_argument_count": [pos()],
        "statements_record_init": [lo, hi], "statements_scheduling": [lo, hi], "statements_skip_join": [lo, hi],
        "statements_counter_split": [lo, hi], "statements_pair_share": [lo, hi], "statements_arm_roles": [lo, hi],
        "top_statement_starts": [lo, hi], "split_operator": [rng.choice(["&&", "&", "+", ",", "=", "|", "x"])],
        "parameter_texts": [rng.randint(0, n), hi], "block_chains": [lo, hi], "open_stack_strict": [lo, hi],
        "bracket_chains": [lo, hi], "operator_cuts": [rng.choice(["+-*&|", "+", "&|", "*", "-"])],
        "statement_start_in_block": [rng.randint(-2, n), rng.randint(0, n + 1)],
        "top_offsets": [rng.choice(",;x &"), rng.randint(1, 3)], "top_pieces": [rng.choice(",;x &"), rng.randint(1, 3)],
        "c_own_loop_statements": [lo, hi, rng.choice(["break", "continue", "x", "for", "{", "a;"])],
        "paren_depth_table": [lo, hi], "conjuncts": [lo, hi], "statement_start_before": [rng.randint(0, n + 1), rng.randint(-2, n)],
    }[name]
    return text, spec


WITH_MISS = {"close_if", "close_every", "close_if_past", "enclosing_end", "open_if", "open_every", "enclosing_open",
             "statement_end", "unmatched_close", "close_pairs", "open_if_floor"}


def cython(name, text, args):
    if name in WITH_MISS:
        args = [*args, None]  # `miss`: None, so a miss prints as "none"
    try:
        return getattr(_scan, name)(text, *args)
    except TypeError as exc:  # the twin hook is unset in this process: the kernel handed over to it
        if "NoneType" in str(exc):
            return NotImplemented
        raise


sys.path.insert(0, str(Path(__file__).resolve().parent))
import golden_dump  # noqa: E402  (with GOLDEN_OUT set, keeps agreeing cases for the pure-Rust tests)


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
        for (t, args), a, line in zip(rows, answers, lines):
            want = fmt(cython(name, t, args))
            if want != a:
                wrong += 1
                if wrong <= 3:
                    print(f"  {name}({t!r}, {args}): cython {want} rust {a}")
            elif a != "ni":
                golden_dump.offer("kernels", name, "kernels", line, a, "fire" if golden_dump.firing(a) else "idle")
        print(f"{name}: {cases - wrong}/{cases} agree")
        bad += bool(wrong)
    sys.exit(1 if bad else 0)


main()
