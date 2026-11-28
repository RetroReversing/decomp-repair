"""Generators for shared_return_goto_inline (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    n = rng.randint(0, 3)
    labels = [rng.choice(["__shared_return_0", "__shared_return_1", "done", "L1"]) for _ in range(n)]
    body = []
    for lab in labels:
        k = rng.choice(["0", "1", "0x10", "-1", "5u", "x", "f()"])
        sp = rng.choice([" ", "", "\n"])
        body.append(f"if (c) {{ {lab}{sp}:{sp}return {k}; }}")
        for _ in range(rng.randint(0, 3)):
            body.append(rng.choice([f"goto {lab};", f"goto  {lab} ;", f"goto {lab}x;", "goto other;", common.c_text(rng, 3)]))
    if rng.random() < .3:
        body.append(common.c_text(rng, 5))
    rng.shuffle(body)
    name = "func_80001234" if rng.random() < .9 else "missing"
    return [func(rng, "\n    ".join(body)), name]


FUNCTIONS = {"shared_return_goto_inline.variants": variants}
