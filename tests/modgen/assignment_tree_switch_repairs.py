"""Generators for assignment_tree_switch_repairs (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func

VARS = ["r", "g", "b", "a"]


def lit(rng):
    return rng.choice(["0x40", "0xFF", "0", "1", "255", "0x10U", "-1", "7", "010" if rng.random() < .03 else "5"])


def assigns(rng, ind):
    return "".join(f"{ind}{v} = {lit(rng)};\n" for v in rng.sample(VARS, rng.randint(0, 3)))


def tree(rng, depth, ind, var="t", ks=None):
    k = rng.choice(["0", "1", "2", "3", "0x4"])
    op = rng.choice(["!=", "!=", "=="])
    cond = f"{var} {op} {k}" if rng.random() > .05 else f"{var} {op} {k}U"
    if rng.random() < .05:
        cond = f"u {op} {k}"
    out = f"{ind}if ({cond}) {{\n" + assigns(rng, ind + "    ")
    if depth > 0 and rng.random() < .7:
        out += tree(rng, depth - 1, ind + "    ", var)
    out += assigns(rng, ind + "    ") if rng.random() < .3 else ""
    out += f"{ind}}}"
    if rng.random() < .85:
        out += " else {\n" + assigns(rng, ind + "    ")
        if depth > 0 and rng.random() < .3:
            out += tree(rng, depth - 1, ind + "    ", var)
        out += f"{ind}}}"
    out += "\n"
    if rng.random() < .3:
        out += assigns(rng, ind)
    return out


def variants(rng):
    ind = "    "
    pre = rng.choice(["", "    x = 1;\n", "    if (z) {\n        q = 2;\n    }\n"])
    body = pre + tree(rng, rng.randint(0, 2), ind) + rng.choice(["", "    foo();\n", "    r = 3;\n"])
    if rng.random() < .1:
        body += common.c_text(rng, 2)
    src = func(rng, body.rstrip("\n"))
    return [src, "func_80001234" if rng.random() < .96 else "x"]


FUNCTIONS = {"assignment_tree_switch_repairs.variants": variants}
