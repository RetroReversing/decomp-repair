"""Generators for call_pair_order_peers (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    f = rng.choice(["size_log", "f", "g"])
    pairs = [("h", "w"), ("w", "h")] if rng.random() < .8 else [("h", "w"), ("w", "h"), ("a", "b"), ("b", "a")]
    major = rng.choice(pairs[:2])
    body = []
    for _ in range(rng.randint(3, 8)):
        p, q = major if rng.random() < .8 else rng.choice(pairs)
        if rng.random() < .05:
            q = p
        x, y = ("a", "b") if rng.random() < .9 else ("a", "a")
        ind = rng.choice(["    ", "    ", "\t", ""])
        f2 = f if rng.random() < .93 else "other"
        sp = rng.choice(["", " "])
        body.append(f"{ind}{x} = {f}{sp}({p});{rng.choice(['', ' '])}\n{ind}{y} = {f2}({sp}{q}{sp}) ;")
        if rng.random() < .3:
            body.append("    " + rng.choice(["z = 1;", "if (c) {", "}"]))
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"call_pair_order_peers.variants": variants}
