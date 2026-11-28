"""Generators for multiply_shift_add (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    body = []
    for _ in range(rng.randint(1, 5)):
        var = rng.choice(["arg1", "x", "v", "f"])
        k = rng.choice(["0xA", "10", "3", "5", "9", "0x14", "7", "15", "28", "30", "36", "100", "6", "12", "1", "2", "4", "0x1F", "0X7u", "10L", "0xFFFFFFFF", "17",
                        "0x1f", "63", "2147483647", "255U", "1000000000000"])
        if rng.random() < .02:
            k = rng.choice(["010", "0"])
        sp = rng.choice(["", " ", "  "])
        body.append(rng.choice(["y = ", "z += ", "return "]) + f"({var}{sp}*{sp}{k});")
    if rng.random() < .25:
        body.append(rng.choice(["f32 arg1;", "float *x;", "double  v;", "x.y = 1;", "v . z = 2;"]))
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n    ".join(body)), name]


FUNCTIONS = {"multiply_shift_add.variants": variants}
