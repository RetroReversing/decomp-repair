"""Generators for counter_product_cast: assignments with products of a u16 counter."""
from . import common

COUNTERS = ["i", "j", "k", "n"]
OPERANDS = ["r->tw", "r->th", "w", "a.b", "t", "r -> y", "*p", "x[1]", "f(1)"]


def product(rng):
    c, o = rng.choice(COUNTERS + ["m"]), rng.choice(OPERANDS)
    return f"{o} * {c}" if rng.random() < .5 else f"{c} * {o}"


def rhs(rng):
    p = product(rng)
    r = rng.random()
    if r < .25:
        return p
    if r < .5:
        return f"r->y + {p}"
    if r < .6:
        return f"({p}) + X"
    if r < .7:
        return f"(u16)({p})"
    if r < .78:
        return f"(u16)({product(rng)}) + {product(rng)}"
    if r < .85:
        return f"(u16) ({p})"
    if r < .9:
        return f"{p} * {product(rng)}"
    return rng.choice(["1", "a + b", "x == 2", common.c_text(rng, 3).replace(";", "")])


def source(rng):
    out = ["void f(void) {"]
    for _ in range(rng.randint(0, 3)):
        d = rng.choice(["u16 {}", "unsigned short {}", "register u16 {}", "s16 {}", "u16 {} = 0", "u16 *{}", "  u16 {}, {}2"])
        names = rng.sample(COUNTERS, 2) if "{}2" in d else rng.sample(COUNTERS, 1)
        out.append("    " + d.format(*names).replace("{}", names[0]) + ";")
        if rng.random() < .3:
            out.append("    u16 " + ", ".join(rng.sample(COUNTERS, 2)) + ";")
    for _ in range(rng.randint(1, 5)):
        lhs = rng.choice(["ty", "tx", "a->b", "x", "p.q"])
        op = rng.choice(["="] * 9 + ["==", "+=", "<="])
        out.append(f"    {lhs} {op} {rhs(rng)};")
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["z"])]


FUNCTIONS = {"counter_product_cast.variants": variants}
