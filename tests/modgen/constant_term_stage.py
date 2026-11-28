"""Generators for constant_term_stage (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func

VARS = ["angle", "x", "d.y", "p->z", "temp"]


def stmt(rng):
    to, left = rng.choice(VARS), rng.choice(VARS)
    op1, op2 = rng.choice("+-"), rng.choice("+-")
    sp = rng.choice([" ", "", "\n    "])
    k = rng.choice(["0x455", "5", "16u", "0X1fL", "x", "1 + 2"])
    e = rng.choice(["spread", "a * b", "f(a)", "q[2]", "(a + b)", "spread >> 2", "-s"])
    tail = rng.choice([";", ";", ";", " ;", " + 1;", ""])
    pre = rng.choice(["", "", "if (c) ", "else ", "    ", "/* c */ ", "while (n--) "])
    inner = f"{e} {op2}{sp}{k}"
    if rng.random() < .1:
        inner = f"{e} * {k}"
    return f"{pre}{to} = {left} {op1}{sp}({inner}){tail}"


def variants(rng):
    body = [stmt(rng) for _ in range(rng.randint(0, 6))]
    if rng.random() < .15:
        body.append(rng.choice(["s32 term;", "term = 1;", "int term_;"]))
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    src = func(rng, rng.choice(["\n    ", "\n", " "]).join(body))
    return [src, name]


FUNCTIONS = {"constant_term_stage.variants": variants}
