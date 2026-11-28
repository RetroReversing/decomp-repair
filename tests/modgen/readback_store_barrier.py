"""Generators for readback_store_barrier: runs of one-line stores where the third reads back the second."""
from . import common

LHS = ["a->x", "a->z", "b->y", "p->v", "s->f[2]", "*q", "D_800", "a->x2", "a->z3", "t"]
RHS = ["v", "0.0f", "angle", "a->x", "b->y + 1", "func(1)", "a->z", "a->x2 * 2", "M2C_FIELD(a, f32 *, 0x40)", "0", "c"]


def line(rng, ind):
    lhs = rng.choice(LHS)
    r = rng.random()
    if r < .75:
        return f"{ind}{lhs} = {rng.choice(RHS)};"
    if r < .8:
        return f"{ind}{lhs} += {rng.choice(RHS)};"
    if r < .85:
        return f"{ind}if (x) {lhs} = 1;"
    if r < .9:
        return f"{ind}return {rng.choice(RHS)};"
    if r < .93:
        return f"{ind}{lhs} == 1;"
    return ind + common.c_text(rng, 4).replace("\n", " ")


def source(rng):
    out = ["void f(void) {"]
    for _ in range(rng.randint(2, 8)):
        ind = rng.choice(["    "] * 8 + ["\t"])
        if rng.random() < .45:
            l0, l1 = rng.sample(LHS[:6], 2)
            r0 = rng.choice(RHS)
            r2 = rng.choice(["b->y", "f(x)", "q + 1", "v"])
            lhs1 = l1 if rng.random() < .9 else l0
            out += [f"{ind}{l0} = {r0};", f"{ind}{lhs1} = {rng.choice(RHS[:5])};", f"{ind}{rng.choice(LHS)} = {r2} + {lhs1};" if rng.random() < .9 else f"{ind}b->y = {lhs1};"]
        else:
            out.append(line(rng, ind))
        if rng.random() < .08:
            out.append("    /* c */")
    out.append("}")
    return "\n".join(out)


def variants(rng):
    s = source(rng)
    if rng.random() < .1:
        s = s.replace("\n", "\r\n")
    return [s, rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"readback_store_barrier.variants": variants}
