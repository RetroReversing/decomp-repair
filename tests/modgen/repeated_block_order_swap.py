"""Generators for repeated_block_order_swap (tests/module_diff.py): blocks repeating the same two assignments."""
from . import common
from .wave3_m_common import func

NAMES = ["a", "b", "c", "x"]


def variants(rng):
    pair = rng.sample(NAMES, 2)
    body = []
    for _ in range(rng.randint(1, 5)):
        for n in (pair if rng.random() < .9 else rng.sample(NAMES, 2)):
            v = rng.choice(["1", "f(x)", f"{pair[0]} + 1", "x++", "y * 2", f"{pair[1]}", "z - 1", "0x10"])
            sep = rng.choice(["", "", " "])
            body.append(f"    {n} = {v};{sep}" if rng.random() < .93 else f"    {n} == {v};")
        if rng.random() < .5:
            body.append("    " + common.c_text(rng, 3))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"repeated_block_order_swap.variants": variants}
