"""Generators for chained_assignment_split (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func

LV = ["p->a", "p->b", "q->x", "D_80001000", "arr[i]", "*ptr", "(*ptr)", "v", "w", "s.f", "(x)"]

EX = ["t", "p->c", "1.5f", "0x10", "-3", "f(x)", "a + b", "i++", "*src", "src->m", "arr[2]", "u == 1", "-q->z", "7"]


def stmt(rng):
    k = rng.random()
    a, b, e = rng.choice(LV), rng.choice(LV), rng.choice(EX)
    if rng.random() < .01:
        a = "= bad"
    if k < .3:
        return f"    {a} = {b} = {e};"
    if k < .5:
        return f"    {b} = {e};\n    {a} = {b};"
    if k < .6:
        return f"    {b} = {e};\n    {rng.choice(LV)} = {rng.choice([b, b, e])};"
    if k < .7:
        return f"    {b} == {e};"
    if k < .85:
        # the temporary fan-out
        t = rng.choice(["t", "tmp", "if"])
        src = rng.choice(["p->v", "*q", "arr[1]", "g(1)", "x", "a + 1"])
        later = rng.choice([f"    d = f(o, 0, {t});", f"    r = {t};", "    z = 1;", f"    d = {t} + {t};"])
        extra = "\n    y = 2;" * rng.randint(0, 5)
        return f"    {t} = {src};\n    {a} = {t};\n    {rng.choice(LV)} = {t};\n{later}{extra}" + (f"\n    k = {t};" if rng.random() < .2 else "")
    return common.c_text(rng, 4) + ";"


def variants(rng):
    body = "\n".join(stmt(rng) for _ in range(rng.randint(1, 4)))
    if rng.random() < .05:
        body = "    volatile int q;\n" + body
    if rng.random() < .03:
        body = "#define X 1\n" + body
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, body), name]


FUNCTIONS = {"chained_assignment_split.variants": variants}
