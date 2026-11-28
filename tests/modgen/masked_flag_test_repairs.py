"""Generators for masked_flag_test_repairs (tests/module_diff.py): `if (E & K & (cmp))` conditions."""
from .wave3_m_common import func

VALUES = ["x", "arg0->flags", "(a | b)", "*p", "temp_v0 >> 2", "f(a, b)"]
MASKS = ["0xC00", "0x800", "0xC01", "0X10", "12", "7", "0", "010", "0x1", "00", "0xFFFE"]
TESTS = ["(arg1 != NULL)", "(a < b)", "(c == 0)", "(x >= 3)", "(arg1)", "(f(a) != 1)", "(p->q <= r)", "(a > b)"]


def variants(rng):
    stmts = []
    for _ in range(rng.randint(1, 3)):
        v, m, t = rng.choice(VALUES), rng.choice(MASKS), rng.choice(TESTS)
        sp = rng.choice([" ", "", "  "])
        cond = f"{v}{sp}&{sp}{m}{sp}&{sp}{t}"
        if rng.random() < .15:
            cond = f"({cond})"
        if rng.random() < .1:
            cond = f"{cond} && z"
        if rng.random() < .1:
            cond = f"\n{cond}\n"
        stmt = f"    if ({cond}) {{\n        g(1);\n    }}"
        if rng.random() < .2:
            stmt = f"    if (q) {{\n    {stmt}\n    }}"
        if rng.random() < .1:
            stmt += "\n    while (y) { }"
        stmts.append(stmt)
    return [func(rng, "\n".join(stmts)), "func_80001234" if rng.random() < .95 else "nothere"]


FUNCTIONS = {"masked_flag_test_repairs.variants": variants}
