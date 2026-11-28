"""Generators for postinc_copy_merge.variants: `t = G; G = t + 1;` pairs."""
from . import common

TEMPS = ["id", "temp_v0", "t", "idx"]
GLOBALS = ["D_8017B220", "gCount", "G", "cur"]


def pair(rng):
    t, g = rng.choice(TEMPS), rng.choice(GLOBALS)
    if rng.random() < .05:
        t = g
    sep = rng.choice([" ", "\n    ", "", "  "])
    k = rng.random()
    if k < .35:
        upd = f"{g} = {t} + 1;"
    elif k < .5:
        upd = f"{g} = {t}+1U;"
    elif k < .62:
        upd = f"{g} = 1 + {t};"
    elif k < .75:
        upd = f"{g} = {t} - 1;"
    elif k < .82:
        upd = f"{g} = {t} + 2;"
    elif k < .88:
        upd = f"{rng.choice(GLOBALS)} = {t} + 1;"
    else:
        upd = f"{g} += 1;"
    return f"{t} = {g};{sep}{upd}"


def source(rng):
    body = []
    for _ in range(rng.randint(1, 5)):
        k = rng.random()
        if k < .7:
            body.append("    " + pair(rng))
        elif k < .8:
            body.append("    x." + pair(rng))
        elif k < .85:
            body.append("    if (a) { " + pair(rng) + " }")
        else:
            body.append("    " + common.c_text(rng, 4))
    if rng.random() < .05:
        body.append("    asm(\"nop\");")
    return "void f(void) {\n" + "\n".join(body) + "\n}\n"


def variants(rng):
    return [source(rng), "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"postinc_copy_merge.variants": variants}
