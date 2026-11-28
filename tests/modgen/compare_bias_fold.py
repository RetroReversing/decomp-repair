"""Generators for compare_bias_fold (tests/module_diff.py): `(E + c) <op> K` compares and `(i + 1) <= (B)` loop guards."""
from . import common
from .wave3_m_common import func


def site(rng):
    e = rng.choice(["x", "rand(100)", "a->b", "f(1, 2)", "i", "(u16)v", "x ? 1 : 2", "y = 3", "a && b", "n"])
    c = rng.choice(["1"] * 12 + ["2", "3", "0x1", "0", "5"] + ["010"] * (rng.random() < .05))
    op = rng.choice(["<=", "<", ">=", ">", "<=", "<=="])
    k = rng.choice(["33", "0x21", "0x10", "100", "1", "2", "4U", "0xFFu", "5", "0x2A", "9"] + ["007"] * (rng.random() < .03))
    if rng.random() < .2:
        bound = rng.choice(["(u16)rec->count", "(n)", "(a + (b))", "(x"])
        return f"if (({e} + 1) <= {bound}) {{ x = 1; }}"
    return rng.choice(["if (", "while (", "y = ", "return "]) + f"(({e} + {c}) {op} {k}" + rng.choice([")", ") ", "))", ""]) + rng.choice([" { x = 1; }", ";", ""])


def variants(rng):
    body = "\n    ".join(site(rng) for _ in range(rng.randint(0, 4)))
    if rng.random() < .1:
        body += "\n    " + common.c_text(rng, 4)
    return [func(rng, body), "func_80001234" if rng.random() < .95 else "missing"]


FUNCTIONS = {"compare_bias_fold.variants": variants}
