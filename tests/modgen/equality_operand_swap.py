"""Generators for equality_operand_swap (tests/module_diff.py): `if (x == y)` tests of plain identifiers among noise."""
from . import common

OPERANDS = ["x", "y", "temp_v0", "arg0", "D_80001000", "sizeof", "return", "if", "while", "x", "1", "p->a", "var_a1"]
OPS = ["==", "!=", "==", "<", "&&"]


def variants(rng):
    parts = []
    for _ in range(rng.randint(0, 16)):
        kw = rng.choice(["if", "while", "if", "for", "switch"])
        a, b = rng.choice(OPERANDS), rng.choice(OPERANDS) if rng.random() < .9 else None
        b = a if b is None else b
        sp = lambda: rng.choice(["", " ", "  ", "\n"])
        parts.append(f"{kw}{sp()}({sp()}{a}{sp()}{rng.choice(OPS)}{sp()}{b}{sp()}) {{ {common.c_text(rng, 2)} }}")
        parts.append(rng.choice(["\n", " ", "\n    "]))
    return ["".join(parts), "func_80001234"]


FUNCTIONS = {"equality_operand_swap.variants": variants}
