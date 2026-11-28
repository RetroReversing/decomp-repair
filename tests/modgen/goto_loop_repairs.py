"""Generators for goto_loop_repairs (tests/module_diff.py): m2c's two-`if` loop with a shared step label."""
from . import common
from .wave3_m_common import func

CONDS = ["A == 0", "B != arg1", "i >= 0x21U", "p->x < 3", "(a) && b", "x", "*p == y", "!(a <= b)", "a || b", "a = b", "q < r ? 1 : 0", "a >= b"]


def variants(rng):
    ind = rng.choice(["    ", "    ", "  ", "\t"])
    loop, label = rng.choice([("loop_1", "block_8"), ("loop_2", "block_3"), ("top", "step")])
    steps = [rng.choice(["off += 0xE8;", "n++;", "m -= 4;", "q = r;"]) for _ in range(rng.randint(0, 2))]
    steps2 = list(steps) if rng.random() < .85 else steps + ["k++;"]
    body = [rng.choice(["i += 1;", "p += 8;", "x(a, b);"]) for _ in range(rng.randint(0, 3))]
    c = lambda: rng.choice(CONDS)
    t = []
    t.append(f"{loop}:")
    t.append(f"{ind}if ({c()}) {{")
    t += [f"{ind}    {s}" for s in steps]
    t.append(f"{ind}    goto {label};")
    t.append(f"{ind}}}")
    t.append(f"{ind}if ({c()}) {{")
    t += [f"{ind}    {s}" for s in steps2]
    t.append(f"{label}:")
    t += [f"{ind}    {s}" for s in body]
    t.append(f"{ind}    if ({c()}) {{")
    t.append(f"{ind}        return {rng.choice(['0', '0 ', ' x'])};")
    t.append(f"{ind}    }}")
    t.append(f"{ind}    goto {loop};" if rng.random() > .1 else f"{ind}    goto other;")
    t.append(f"{ind}}}")
    t.append(f"{ind}return {rng.choice(['1', 'y + 1', '1 '])};")
    if rng.random() < .1:
        t.append(f"{ind}goto {label};")
    if rng.random() < .05:
        t.append(common.c_text(rng, 5))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(t)), name]


FUNCTIONS = {"goto_loop_repairs.variants": variants}
