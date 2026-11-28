"""Generators for self_mask_split (tests/module_diff.py): `v = ((v & m) << 16) / 76;` statements."""
from .wave3_m_common import func


def stmt(rng):
    v = rng.choice(["v", "temp_s0", "x", "var_a1"])
    w = v if rng.random() < .93 else "w"
    m = rng.choice(["mask", "0xFF", "0x3FF", "M", "12", "0", "(3)"])
    op = rng.choice(["((%s & %s) << 16) / 76", "(%s & %s) << 2", "((%s & %s) + 1)", "(%s & %s)", "(((%s & %s)) >> 3) * 5", "(%s & %s) + f(1)", "((%s & %s) * (2 + 3)"])
    body = op % (w, m)
    sp = rng.choice([" ", "", "  "])
    if rng.random() < .7 and body.count("(") == body.count(")") + (1 if body.startswith("((") and rng.random() < 0 else 0):
        pass
    s = f"{v}{sp}={sp}{body};"
    return s


def variants(rng):
    lines = []
    for _ in range(rng.randint(1, 3)):
        s = stmt(rng)
        r = rng.random()
        if r < .1:
            s = f"if (c) {s}"
        elif r < .15:
            s = f"else {s}"
        elif r < .2:
            s = f"x = 1; {s}"
        elif r < .25:
            s = f"label: {s}"
        lines.append("    " + s)
    if rng.random() < .1:
        lines.insert(0, "    " + stmt(rng))
    return [func(rng, "\n".join(lines)), "func_80001234" if rng.random() < .95 else "nothere"]


FUNCTIONS = {"self_mask_split.variants": variants}
