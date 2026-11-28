"""Generators for helper_call_expand (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    hs = []
    counts = []
    for k in range(rng.randint(1, 3)):
        order = rng.choice(["inline static", "static inline", "static", "inline"])
        params = rng.choice([["u8 a", "int b"], ["s32 x"], ["a"], [], ["u8 *p", "int (*f)(int, int)"], ["int a", "int b", "int c"]])
        names = [q.split()[-1].lstrip("*") for q in params]
        pool = names or ["g"]
        expr = rng.choice([f"({pool[0]} != 0) && ((--g) == {pool[-1]})", f"{pool[0]} + {pool[-1]}", f"{pool[0]} * {pool[0]}", f"{pool[0]} < 3", "g + 1"])
        counts.append(len(params))
        hs.append(f"{order} {rng.choice(['int', 'u8', 'unsigned int'])} h{k}({', '.join(params)}) {{ return {expr}; }}\n")
    calls = []
    for _ in range(rng.randint(1, 4)):
        h = rng.randrange(len(hs))
        pool = ["gA", "1", "x", "(u8)q", "0x10", "(int)gW", "7", "a", "u"]
        args = ", ".join(rng.choice(pool) for _ in range(counts[h])) if rng.random() < .85 else rng.choice(["gA, 1", "x", "a", "(u8)q, 0x10", "f(1), 2", "x, y, z", "", "u, v", "(int)gW, 7", "a[1], 2"])
        calls.append(f"if (h{h}({args})) {{ n++; }}")
    if rng.random() < .1:
        calls.append("x.h0(1, 2);")
    body = "\n    ".join(calls)
    if rng.random() < .1:
        body += "\n" + common.c_text(rng, 4)
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, body, pre="".join(hs)), name]


FUNCTIONS = {"helper_call_expand.variants": variants}
