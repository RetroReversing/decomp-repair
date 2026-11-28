"""Generators for product_negation_move: `e * -K`, `(-e) * K`, `-(e * K)` in assignments, casts and calls."""
from . import common

OPERANDS = ["g", "a->b", "x[2]", "(a + b)", "(s32) q", "obj.f", "(u8) z", "p->q[3]", "f(1)", "w++", "fl", "(g << 2)", "(u16)(a * 3)", "v"]
KS = ["20", "0x14", "3", "8", "1", "0", "5U", "10", "2", "7", "0x10", "6", "12"]


def product(rng):
    e, k = rng.choice(OPERANDS), rng.choice(KS) if rng.random() > .01 else "08"
    form = rng.randrange(9)
    return [f"{e} * -{k}", f"{e} * (-{k})", f"-{k} * {e}", f"(-{k}) * {e}", f"(-{e}) * {k}", f"-{e} * {k}", f"{k} * -{e}",
            f"{k} * (-{e})", f"-({e} * {k})"][form]


def source(rng):
    out = ["void f(void) {"]
    for _ in range(rng.randint(1, 3)):
        p = product(rng)
        stmt = rng.choice([f"    t = field + (f32) ({p});", f"    t = {p};", f"    u = x + ({p}) + 1;", f"    g({p}, 2);",
                           f"    return {p};", f"    t = - ({p});", f"    t = a - {p};", f"    /* {p} */ t = 1;"])
        out.append(stmt)
        if rng.random() < .15:
            out.append(f"    {rng.choice(['f32', 'int', 'volatile int'])} {rng.choice(['fl', 'g', 'v'])};")
        if rng.random() < .2:
            out.append("    " + common.c_text(rng, 3).replace("\n", " "))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    header = rng.choice(["", "", "extern f32 fl;", "volatile int v;", "float g;"])
    return [source(rng), rng.choice(["f", "z"]), header if rng.random() < .9 else None]


FUNCTIONS = {"product_negation_move.variants": variants}
