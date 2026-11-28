"""Generators for branch_choice_ternary (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def arm(rng, v, e, spacing):
    return f"{{{spacing}{v} = {e};{spacing}}}"


def site(rng):
    v = rng.choice(["d", "out", "x"])
    v2 = v if rng.random() < .92 else "other"
    cond = rng.choice(["t >= 0", "a < b", "a == b", "x != 0", "(a) <= (b)", "!(a > b)", "f(x, y)", "a && b", "a < b, c", "p->q >= 3", "!(a < b)", "a << 1", "t>=0", "a ? b : c"])
    ea = rng.choice(["t", "a + 1", "f(a, b)", "g(a)", "x, y", "(a, b)", "arr[i]", "-t", "a == b"])
    eb = rng.choice(["-t", "b", "0", "h(1, 2)", "c, d", "arr[i + 1]", "a"])
    sp = rng.choice([" ", "", "\n    "])
    els = rng.choice([" else ", " else", "\nelse ", " else"])
    out = f"if ({cond}){sp}{arm(rng, v, ea, sp)}{els}{sp}{arm(rng, v2, eb, sp)}"
    if rng.random() < .1:
        out += rng.choice([" else if (z) { y = 1; }", " else { y = 2; }", " x = 3;"])
    return out


def variants(rng):
    body = []
    for _ in range(rng.randint(1, 3)):
        body.append(site(rng))
        if rng.random() < .4:
            body.append(rng.choice(["y = 1;", "return d;", "{ z = 1; }"]))
    if rng.random() < .1:
        body.append(common.c_text(rng, 5))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n    ".join(body)), name]


FUNCTIONS = {"branch_choice_ternary.variants": variants}
