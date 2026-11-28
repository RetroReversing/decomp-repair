"""Generators for callee_layout.extent: a callee body writing constant indices of its parameter."""
from . import common

PARAMS = ["out", "dst", "v", "p"]


def body(rng, param):
    n = rng.choice([0, 1, 2, 2, 3, 4, 4, 4, 8, 16, 32, 5, 7, 33])
    order = list(range(n))
    rng.shuffle(order)
    if rng.random() < .08 and n > 2:
        order.pop(rng.randrange(len(order)))  # a hole
    lines = []
    for k in order:
        val = rng.choice(["0", "1", "x", "a + b", "(float)k"])
        lines.append(f"    {rng.choice(['', ' '])}{param}[{rng.choice(['', ' '])}{k}{rng.choice(['', ' '])}] {rng.choice(['=', '=', '= ', '=', '=='] if rng.random() < .1 else ['=', '= '])} {val};")
    extra = rng.random()
    if extra < .05:
        lines.append(f"    x = {param};")
    elif extra < .1:
        lines.append(f"    q = foo({rng.choice(['1', 'a'])});")
    elif extra < .14:
        lines.append("    for (i = 0; i < 4; i++) { }")
    elif extra < .17:
        lines.append("    goto end;")
    elif extra < .2:
        lines.append(f"    {param}[x] = 1;")
    elif extra < .23:
        lines.append(f"    other[1] = 2; {param}x[0] = 1;")
    elif extra < .25:
        lines.append("    " + common.c_text(rng, 4))
    rng.shuffle(lines) if rng.random() < .3 else None
    return "{\n" + "\n".join(lines) + "\n}"


def extent(rng):
    param = rng.choice(PARAMS)
    return [body(rng, param), param if rng.random() < .93 else rng.choice(["a.b", "", "x*"])]


FUNCTIONS = {"callee_layout.extent": extent}
