"""Generators for paired_store_chain (tests/module_diff.py): adjacent assignments of one variable through two pointers."""
from . import common

TARGETS = ["a->x", "b->x", "p->v[1]", "*q", "q[2]", "d.f", "*(f32 *)(r + 4)", "g(a)->y", "M2C_FIELD(p, f32 *, 4)", "x", "M2C_BITWISE(u32, v)", "a->x ", "foo(1)[3]", "s.t == 1"]
VALUES = ["v", "t", "temp_f0", "0", "1.0f", "a", "x1", "p"]


def pair(rng, ind):
    value = rng.choice(VALUES[:3] * 4 + VALUES)
    t1, t2 = rng.choice(TARGETS[:6] * 3 + TARGETS), rng.choice(TARGETS[:6] * 3 + TARGETS)
    if rng.random() < .1:
        t2 = t1
    eol = rng.choice(["", "", " ", "  "])
    ind2 = rng.choice([ind, ind, ind, ""])
    v2 = value if rng.random() < .92 else rng.choice(VALUES)
    return f"{ind}{t1} = {value};{eol}\n{ind2}{t2} = {v2};{eol}\n"


def source(rng):
    out = ["void f(void) {\n"]
    for _ in range(rng.randint(1, 6)):
        ind = rng.choice(["    ", "    ", "\t", ""])
        r = rng.random()
        if r < .6:
            out.append(pair(rng, ind))
        elif r < .7:
            out.append(pair(rng, ind) + f"{ind}{rng.choice(TARGETS[:6])} = {rng.choice(VALUES[:3])};\n")  # a triple
        else:
            out.append(f"{ind}{common.c_text(rng, 4)};\n")
    out.append("}\n")
    return "".join(out)


def variants(rng):
    s = source(rng)
    if rng.random() < .05:
        s = s.replace(" = ", " =", 1)
    return [s, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"paired_store_chain.variants": variants}
