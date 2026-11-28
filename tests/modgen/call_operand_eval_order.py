"""Generators for call_operand_eval_order (tests/module_diff.py): `x = g(a) * u - h(a) * v;` statements."""
from . import common

OPS = ["+", "-", "*", "+", "-"]
OPERANDS = ["g(a)", "h(a, b)", "coss(a) * u", "(s32)(dx * coss(a)) >> 15", "x", "7", "M2C_FIELD(p)", "sizeof(x)", "k[1]", "p->f",
            "1.0e-5", "-q", "a++", "f(g(1))", "(h(2) + 3)", "x->y(1)", "if (a)", "q[f(2)]"]


def expr(rng, depth=0):
    n = rng.randint(1, 3)
    parts = []
    for i in range(n):
        o = rng.choice(OPERANDS) if depth > 1 or rng.random() < .7 else "(" + expr(rng, depth + 1) + ")"
        parts.append(o)
        if i < n - 1:
            parts.append(rng.choice(OPS))
    s = rng.choice(["", " "]).join(parts) if rng.random() < .3 else " ".join(parts)
    if rng.random() < .25:
        s = "(" + s + ")"
    return s


def statement(rng):
    op = rng.choice(["=", "=", "+=", "-=", "==", "*=", "<="])
    return "    " + rng.choice(["x", "dz", "a[i]", "p->f", "*q"]) + " " + op + rng.choice([" ", "", "\n  "]) + expr(rng) + rng.choice([";", ";", ";", ","])


def variants(rng):
    parts = [statement(rng) for _ in range(rng.randint(0, 4))]
    if rng.random() < .3:
        parts.append(common.c_text(rng, 6))
    return ["void func_80001000(void) {\n" + "\n".join(parts) + "\n}\n", "func_80001000", ""]


FUNCTIONS = {"call_operand_eval_order.variants": variants}
