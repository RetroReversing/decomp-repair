"""Generators for loop_exit_value_block (tests/module_diff.py): `X = 0; while (C) { X = E; if (T) break; MID X = 0; }` loops."""
from .wave3_m_common import func


def loop(rng, x):
    cond = rng.choice(["i < n", "p != NULL", f"{x} == 0" if rng.random() < .1 else "i < 8", "*p"])
    value = rng.choice(["p", "*q", "a + b", "t[i]", f"{x} + 1" if rng.random() < .1 else "i"])
    test = rng.choice(["*p == k", "p->id == id", f"{x} > 3" if rng.random() < .1 else "t[i] == 0"])
    mid = rng.choice(["", "i++;", "p = p->next;\n        i++;", "p++; i++;", f"g({x});" if rng.random() < .1 else "k++;", "if (a) { b(); }" if rng.random() < .1 else "j++;"])
    nl = rng.choice(["\n        ", " "])
    return (f"    {x} = 0;\n    while ({cond}) {{{nl}{x} = {value};{nl}if ({test}) break;{nl}{mid}{nl}{x} = 0;\n    }}")


def variants(rng):
    parts = []
    for _ in range(rng.randint(1, 3)):
        x = rng.choice(["found", "hit", "res"])
        parts.append(loop(rng, x))
    if rng.random() < .1:
        parts.append("    asm(\"nop\");")
    if rng.random() < .1:
        parts.append("    volatile int v;")
    if rng.random() < .2:
        parts.append("    found = 0;\n    while (z) { y++; }")
    return [func(rng, "\n".join(parts)), "func_80001234" if rng.random() < .95 else "nothere"]


FUNCTIONS = {"loop_exit_value_block.variants": variants}
