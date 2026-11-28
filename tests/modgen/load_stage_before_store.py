"""Generators for load_stage_before_store: a memory store followed by a guarded table store or a global-pointer call."""
from . import common

STORES = ["gChased = NULL;", "state = 2;", "a->x = 1;", "arr[3] = 0;", "*p = 4;", "x = 3;", "T y = 1;", "s32 z = 0;", "if (c) w = 1;", "g.h = 5;", "tab[i] = 1;", "return 1;", "q++;"]
READS = ["M", "gp->flag", "*gq", "x", "D_80001000"]


def source(rng):
    out = ["void f(void) {"]
    for _ in range(rng.randint(1, 5)):
        r = rng.random()
        if r < .4:
            read = rng.choice(READS)
            out.append("    " + rng.choice(STORES))
            tab = rng.choice(["tab", "flags", "tab"])
            out.append(f"    if ({read}) {tab}[{read if rng.random() < .9 else 'N'}] = {rng.choice(['1', '0', 'v'])};")
        elif r < .8:
            g = rng.choice(["gp", "gq", "gp", "x"])
            out.append("    " + rng.choice(STORES))
            out.append(f"    {rng.choice(['link', 'f', 'put'])}({rng.choice(['', 'a, ', '1, '])}*{g}{rng.choice(['', ', obj, 0', ', *gq'])});")
        else:
            out.append("    " + rng.choice(STORES + [common.c_text(rng, 3).replace("\n", " ")]))
        if rng.random() < .1:
            out.append("    probe = 1;")
    out.append("}")
    return "\n".join(out)


def decls(rng):
    out = []
    for g, t in [("gp", "T"), ("gq", "struct  Foo"), ("x", "int"), ("gChased", "void")]:
        if rng.random() < .55:
            out.append(rng.choice([f"extern {t} *{g};", f"extern {t}  * {g} ;", f"extern {t} {g};"]))
    for n in ["gChased", "state", "x"]:
        if rng.random() < .4:
            out.append(f"extern int {n};")
    return "\n".join(out)


def variants(rng):
    src, d = source(rng), decls(rng)
    where = rng.random()
    if where < .4:
        return [d + "\n" + src, "f", rng.choice(["", None])]
    if where < .8:
        return [src, "f", d]
    if where < .9:
        return [d + "\n" + src, "f", d]
    return [src, rng.choice(["f", "z"]), None]


FUNCTIONS = {"load_stage_before_store.variants": variants}
