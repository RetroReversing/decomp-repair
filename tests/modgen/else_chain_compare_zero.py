"""Generators for else_chain_compare_zero (tests/module_diff.py): if / else if chains on one expression."""
from . import common
from .wave3_m_common import func


def number(rng):
    return rng.choice(["1", "4", "0", "0x0", "2", "0x10", "3U", "007", "0X1F", "5L", "00"])


def chain(rng):
    expr = rng.choice(["v", "p->kind", "a.b[1]", "arg0", "tbl[i + 1]", "x"])
    parts = []
    for i in range(rng.randint(1, 4)):
        e = expr if rng.random() < .85 else "other"
        op = rng.choice(["==", "==", "!="])
        sp = rng.choice([" ", "", "  "])
        cond = f"if{sp}({e}{sp}{op}{sp}{number(rng)})"
        body = rng.choice(["{ y = 1; }", "{\n        if (z) { w = 2; }\n    }", "{ }", "y = 1;"])
        if i == 0:
            parts.append(f"{cond} {body}")
        else:
            parts.append(rng.choice([f"else {cond} {body}", f"else {cond} {body}", f"else\n    {cond} {body}", f"{cond} {body}"]))
    return "\n    ".join(parts)


def variants(rng):
    body = "    " + "\n    ".join(chain(rng) for _ in range(rng.randint(1, 3)))
    if rng.random() < .1:
        body += "\n    " + common.c_text(rng, 4)
    return [func(rng, body), "func_80001234" if rng.random() < .95 else "missing"]


FUNCTIONS = {"else_chain_compare_zero.variants": variants}
