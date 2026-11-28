"""Generators for early_return_guard_block (tests/module_diff.py): `if (C) { return K; } REST` guards."""
import random

from . import common
from .wave3_m_common import func

CONDS = ["disabled", "!disabled", "best == -1", "a != b", "x < 3", "x >= y", "a > 1", "p->f <= 2", "a && b", "a || b", "(a == 1)",
         "f(x) == 0", "a ? b : c", "!(a == b)", "a.b", "x -> y", "a << 2 > 1", "a, b", "a == 1 && b == 2", "p"]
VALUES = ["-1", "0", "1", "NULL", "- 1", "x", "0x10"]


def guard(rng, ind, value, braces):
    cond = rng.choice(CONDS)
    if braces:
        return f"{ind}if ({cond}) {{\n{ind}    return {value};\n{ind}}}"
    return f"{ind}if ({cond}) return {value};"


def rest(rng, ind, value, final=True):
    lines = [f"{ind}{rng.choice(['x = 1;', 'foo(a);', 'y += 2;', 'bar();'])}" for _ in range(rng.randint(1, 3))]
    if rng.random() < .15:
        lines.append(f"{ind}lbl:")
    if final:
        lines.append(f"{ind}return {rng.choice([value, 'x', '1'])};")
    return lines


def variants(rng):
    value = rng.choice(VALUES)
    ind = "    "
    lines = []
    shape = rng.random()
    if shape < .5:
        lines.append(guard(rng, ind, value, rng.random() < .6))
        lines += rest(rng, ind, value, rng.random() < .9)
    elif shape < .85:
        outer = rng.choice(CONDS)
        lines.append(f"{ind}if ({outer}) {{")
        lines.append(guard(rng, ind * 2, value, rng.random() < .6))
        lines += rest(rng, ind * 2, value, rng.random() < .9)
        lines.append(f"{ind}}}")
        lines.append(f"{ind}{rng.choice([f'return {value};', f'return {value};', 'return 5;', 'else { z(); }', 'foo();'])}")
    else:
        lines.append(f"{ind}x = 0;")
        lines.append(guard(rng, ind, value, rng.random() < .6))
        if rng.random() < .3:
            lines.append(f"{ind}else {{ z(); }}")
        lines += rest(rng, ind, value)
        lines.append(guard(rng, ind, value, True))
        lines += rest(rng, ind, value)
    if rng.random() < .1:
        lines.insert(0, f"{ind}else if (a) {{ b(); }}")
    if rng.random() < .1:
        lines.append(common.c_text(rng, 3))
    name = "func_80001234" if rng.random() < .96 else "missing"
    return [func(rng, "\n".join(lines)), name]


def negate(rng):
    return [rng.choice(CONDS) if rng.random() < .8 else common.c_text(rng, 5)]


FUNCTIONS = {"early_return_guard_block.variants": variants, "early_return_guard_block._negate": negate}
