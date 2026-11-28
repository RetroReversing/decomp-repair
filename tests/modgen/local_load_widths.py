"""Generators for local_load_widths: locals assigned only from one narrow load, and `__base_SYM = SYM;` caches."""
from . import common

TYPES = ["s8", "u8", "s16", "u16", "s32", "int", "u32"]
LOADS = ["s8", "u8", "s16", "u16"]


def load_rhs(rng, t):
    form = rng.random()
    if form < .6:
        return f"*((({t} *) (p + {rng.randint(0, 9)})))"[1:-1] if False else f"*(({t} *) (p + {rng.randint(0, 9)}))"
    if form < .8:
        return f"((Field_{t} *) q)->v"
    return rng.choice(["x + 1", "f(2)", "*p", "0"])


def source(rng):
    out = ["void f(int *p) {"]
    names = ["a", "b", "c", "idx"][:rng.randint(1, 4)]
    kinds = {}
    for n in names:
        kinds[n] = rng.choice(LOADS)
        out.append(f"    {rng.choice(TYPES + LOADS)} {n};")
    for _ in range(rng.randint(0, 2)):
        out.append(f"    int *__base_{rng.choice('xy')};")
    out.append("    __base_x = SYM;" if rng.random() < .6 else "")
    for n in names:
        t = kinds[n] if rng.random() < .8 else rng.choice(LOADS)
        op = rng.choice(["=", "=", "=", "=", "+=", "=="[:1]])
        out.append(f"    {n} {op} {load_rhs(rng, t)};")
        if rng.random() < .3:
            out.append(f"    {n} = {load_rhs(rng, t)};")
        if rng.random() < .15:
            out.append(f"    {rng.choice(['&' + n, n + '++', '++' + n])};")
        if rng.random() < .3:
            out.append(f"    use(__base_x, {n});")
    if rng.random() < .5:
        out.append("    " + common.c_text(rng, 3).replace("\n", " "))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["z"])]


FUNCTIONS = {"local_load_widths.variants": variants}
