"""Generators for halfword_byte_pair_split: `id = (u16)(p[0] | (p[7] << 8)); if (id != 0) { t = f(); ...`."""
from . import common

EXPRS = ["(u16)(p[0] | (p[7] << 8))", "p[0] | (p[7] << 8)", "(p[7] << 8) | p[0]", "__repair_inline(a[1] | (a[2] << 4))",
         "(u16) ((b << 8) | c)", "x | y", "a | (b << 8) | c", "(u16)(id | (q << 8))", "a || (b << 2)", "(a | b) << 3", "p[0] | (p[7] << 8) | 1"]
DECLS = ["u16", "s32", "int", "unsigned", "unsigned int", "u32", "s16", "unsigned long"]


def source(rng):
    var = rng.choice(["id", "v", "id"])
    out = []
    if rng.random() < .5:
        out.append(f"void *f();" if rng.random() < .5 else "int g();")
    out.append("void h(u8 *p) {")
    if rng.random() < .8:
        out.append(f"    {rng.choice(DECLS)} {var};")
    out.append("    int t;")
    if rng.random() < .1:
        out.append("    volatile int z;")
    out.append(f"    {var} = {rng.choice(EXPRS)};")
    guard = rng.choice([f"if ({var})", f"if ({var} != 0)", f"if ({var} == 0)", f"if (q)"])
    call = rng.choice(["t = f();", "f();", "g();", "t = g(1);"])
    out.append(f"    {guard} {{\n        {call}\n    }}")
    if rng.random() < .3:
        out.append(f"    {var} = {rng.choice(EXPRS)};")
    if rng.random() < .3:
        out.append("    " + common.c_text(rng, 3).replace("\n", " "))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["h"] * 9 + ["z"])]


FUNCTIONS = {"halfword_byte_pair_split.variants": variants}
