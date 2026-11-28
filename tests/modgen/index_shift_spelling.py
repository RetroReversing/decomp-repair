"""Generators for index_shift_spelling (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def line(rng):
    x = rng.choice(["idx", "i", "gU8", "n"])
    k = rng.choice(["2", "4", "8", "16", "4", "8"])
    sh = rng.choice(["1", "2", "3", "4", "2", "3"])
    sp = rng.choice(["", " "])
    expr = rng.choice([
        f"base + {x} * {k}", f"base + ({x} * {k})", f"base[{x} * {k}]", f"tbl[ {x}{sp}*{sp}{k} ]", f"p + ({x} << {sh})", f"p + {x} << {sh}", f"a[({x} << {sh})]",
        f"p[{x} << {sh}]", f"p + (( {x} << {sh} ))", f"s2 + ((*((s8 *) p)) * {k})", f"s2 + (({x} + 1) * {k})", f"a[(f({x})) * {k}]", f"q + ((a)) * {k})",
        f"[(y) * {k}]", f"( z + ({x}) * {k})", f"base + {x} * 3", f"base + {x} << 5", f"({x} * {k})",
    ])
    return rng.choice(["y = ", "*p = ", "z += "]) + expr + ";"


def variants(rng):
    body = [line(rng) for _ in range(rng.randint(1, 4))]
    if rng.random() < .1:
        body.append(rng.choice(["asm(\"nop\");", "__asm__ volatile(\"x\");"]))
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n    ".join(body)), name]


FUNCTIONS = {"index_shift_spelling.variants": variants}
