"""Generators for increment_expression_repairs.variants: `i += 1; d = i;` and `d = i; i += 1;` over scalar locals."""
from . import common

VARS = ["i", "j", "count", "temp_v0", "k"]
TYPES = ["s32", "u8", "s16", "int", "unsigned int", "u16", "char"]


def inc(rng, v):
    return rng.choice([f"{v} += 1;", f"{v} = {v} + 1;", f"{v}+=1;", f"{v} = {v}+1 ;", f"{v} += 2;"])


def stmt(rng, locs):
    v = rng.choice(locs)
    d = rng.choice(locs + ["g", "p->x", "p -> y", "q->" + v, v])
    k = rng.random()
    if k < .3:
        return f"{inc(rng, v)} {d} = {v};" if rng.random() < .6 else f"{inc(rng, v)}\n    {d} = {v};"
    if k < .6:
        return f"{d} = {v}; {inc(rng, v)}" if rng.random() < .6 else f"{d} = {v};\n    {inc(rng, v)}"
    if k < .7:
        return f"if (a) {inc(rng, v)} {d} = {v};"
    if k < .75:
        return f"foo(); {d} = {v}; {inc(rng, v)}"
    return common.c_text(rng, 5)


def source(rng):
    locs = rng.sample(VARS, rng.randint(1, 4))
    decl = [f"    {rng.choice(TYPES)} {v};" for v in locs]
    if rng.random() < .1:
        decl.append(f"    {rng.choice(TYPES)} *{rng.choice(locs)};")
    if rng.random() < .1:
        decl.append(f"    volatile s32 {rng.choice(VARS)};")
    body = [("    " + stmt(rng, locs)) for _ in range(rng.randint(1, 10))]
    if rng.random() < .05:
        body.append("    asm(\"nop\");")
    head = rng.choice(["", "", "#define X 1\n"]) if rng.random() < .1 else ""
    return head + "void f(void) {\n" + "\n".join(decl + body) + "\n}\n"


def variants(rng):
    return [source(rng), "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"increment_expression_repairs.variants": variants}
