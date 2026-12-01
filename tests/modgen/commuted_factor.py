"""Generators for commuted_factor (tests/module_diff.py): statements holding `x * y` and `x + y` over reads, compound
operands (quotients, shifts), literals and volatile names, in small typed functions."""
from .wave40_a_common import HEADERS, LEAVES, function, operand


def stmt(rng):
    r = rng.random()
    op = rng.choice(["*", "+", "*", "+", "-", "|"])
    left = operand(rng)
    right = operand(rng)
    e = f"{left} {op} {right}"
    if rng.random() < .25:
        e = f"{e} {rng.choice(['*', '+', '/'])} {operand(rng)}"
    if rng.random() < .15:
        e = f"({e}) {rng.choice(['*', '+'])} {operand(rng)}"
    if r < .5:
        return f"{rng.choice(['x', 't0', 'a'])} = {e};"
    if r < .6:
        return f"return {e};"
    if r < .7:
        return f"foo({e}, {operand(rng)});"
    if r < .78:
        return f"s32 t9 = {e};"
    if r < .85:
        return f"if ({e}) {{ x = 1; }}"
    if r < .9:
        return f"x = y = {e};"
    return f"{rng.choice(['a', 'p[0]'])} += {e};"


def args(rng):
    src = function(rng, [stmt(rng) for _ in range(rng.randint(1, 4))])
    return [src, "func" if rng.random() < .95 else "other"] + ([rng.choice(HEADERS)] if rng.random() < .7 else [])


FUNCTIONS = {"commuted_factor.variants": args}
