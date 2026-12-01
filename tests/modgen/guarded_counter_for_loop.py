"""Generators for guarded_counter_for_loop (tests/module_diff.py): m2c's guarded `do { } while` over a counter, with and without the
identity helper, volatile stepped cursors and identical arms (the chain)."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import test_constants  # noqa: E402

HELPER = "inline static s32 count_of(void *arg0)\n{\n  return (s32) (*((u16 *) (((u8 *) arg0) + 0x40)));\n}\n"
BOUND = "((s32) (*((u16 *) (((u8 *) m) + 0x40))))"
STEPS = ["i += 1;"] * 10 + ["i++;", "++i;", "i = i + 1;", "i += 2;", "j++;"]
GUARDS = ["count_of(m) > 0", "n > 0", "(s32) n > 0", "count_of(m) >= 0", "(n) > 0"]
CONDS = [f"i < {BOUND}", "i < n", "i < (n)", "i <= n", "j < n", "i < (s32) n"]
BODIES = ["r += g(i, out);", "r += i * 3;", "r += g(i, out);", "out[i] = r;", "if (x) { r++; }", "continue;" if False else "r += 2;", "i = 5;"]


def args(rng):
    extra = test_constants("guarded_counter_for_loop")
    if rng.random() < .25 and extra:
        base = rng.choice([v for v in extra.values() if "(" in v])
        if rng.random() < .8:
            return [base, rng.choice(["walk", "trace", "f"])]
    helper = rng.choice([HELPER, HELPER, "", "static s32 count_of(s32 *p) { return p[3]; }\n"])
    start = rng.choice(["  i = 0;\n"] * 6 + ["  m = x; i = 0;\n", "  i = 1;\n", ""])
    body = "\n    ".join(rng.choice(BODIES) for _ in range(rng.randint(1, 2)))
    step = rng.choice(STEPS)
    if rng.random() < .8:
        guard, cond = rng.choice([("count_of(m) > 0", f"i < {BOUND}"), ("n > 0", "i < n"), ("(s32) n > 0", "i < n"), ("(n) > 0", "i < (n)")])
        if not helper and "count_of" in guard:
            helper = HELPER
    else:
        guard, cond = rng.choice(GUARDS), rng.choice(CONDS)
    mid = rng.choice(["", "", "", "", "  r = 1;\n", "  j = i;\n"])
    src = (f"{helper}\ns32 walk(void *m, s32 n, s32 *out)\n{{\n  s32 i;\n  s32 j;\n  s32 r;\n{start}{mid}  r = 0;\n"
           f"  if ({guard})\n  {{\n    do\n    {{\n    {body}\n      {step}\n    }}\n    while ({cond});\n  }}\n  return r;\n}}\n")
    if rng.random() < .1:
        src = src.replace("do", "dox", 1)
    return [src, rng.choice(["walk"] * 9 + ["g"])]


FUNCTIONS = {"guarded_counter_for_loop.variants": args}
