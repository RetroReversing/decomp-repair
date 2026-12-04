"""Generators for conditional_store_arms_repairs (tests/module_diff.py): `t = A; if (c) { t = B; } *p = t;` shapes (m2c drafts),
with a goto into the next arm's tail, tested temporaries, literal store runs after the store and the near misses."""
from . import common

STORES = ["*out = {t};", "M2C_FIELD(arg0, s16 *, 0) = {t};", "*(s32 *)(p + 0x3C) = {t};", "p->x = {t};", "out[1] = {t};", "q = {t};", "*out = (u16) {t};"]
VALUES = ["0x2AF8", "-0x3A98", "c - 0x3A", "5", "g(c)", "c + 1", "0", "M2C_FIELD(arg0, u8 *, 0x6E)", "c = 2", "t + 1"]
COND = ["c >= 0xCA", "M2C_FIELD(arg0, u8 *, 0x6E) == 0", "p[1] == 0xDE", "t == 0", "g(c)", "c"]
RUN = ["M2C_FIELD(arg0, s16 *, 2) = -0x1F40;", "M2C_FIELD(arg0, u8 *, 0x75) = 9U;", "*out2 = 7;", "p->y = (s16) 3;", "M2C_FIELD(arg0, s32 *, 8) = c;", "p->z = 0x10;", "p->w = 1.5f;"]
TYPES = ["u8", "s16", "s32", "u16", "char", "unsigned char", "s8"]


def site(rng, t):
    store = rng.choice(STORES).format(t=t)
    k = rng.random()
    a, b = rng.choice(VALUES), rng.choice(VALUES)
    if k < .5:
        pre = f"    {t} = {a};\n    if ({rng.choice(COND)}) {{ {t} = {b}; }}\n"
    elif k < .65:
        pre = f"    {t} = {a};\n"
    elif k < .85:
        pre = f"    {t} = {a};\n    if ({rng.choice(COND)}) {{\n        {t} = {b};\n    }}\n"
    else:
        pre = f"    if ({t} == 0) {{\n        {t} = {b};\n    }}\n"
        if rng.random() < .7:
            pre = f"    {t} = {a};\n" + pre
    run = "".join(f"    {r}\n" for r in rng.sample(RUN, rng.choice([0, 0, 1, 2, 3, 5])))
    return pre + f"    {store}\n" + run


def goto_shape(rng, t):
    return (f"    if (p[1] == 0xDE) {{\n        {t} = c - 0x3A;\n        if (c >= 0xCA) {{ {t} = c - 0x3F; }}\n        goto shared;\n    }}\n"
            f"    if (p[1] == 0xDF) {{\n        {t} = c - 0x3A;\nshared:\n        *out = {t};\n        p += 1;\n    }} else {{\n        *out = c;\n    }}\n")


def source(rng, name):
    ts = ["t", "u"]
    decl = "".join(f"    {rng.choice(TYPES)} {t};\n" for t in ts) + "    s32 c;\n"
    body = []
    for _ in range(rng.randint(1, 3)):
        r = rng.random()
        if r < .7:
            body.append(site(rng, rng.choice(ts)))
        elif r < .8:
            body.append(goto_shape(rng, "t"))
        elif r < .9:
            body.append("    " + common.c_text(rng, 4) + "\n")
        else:
            body.append(rng.choice(["    c = p[0];\n", "    g(c);\n", "    *out = u;\n", "    if (c) { *out = 1; } else { *out = 2; }\n", "    c = t;\n", "    return;\n"]))
    tail = rng.choice(["", "", "    *out = t;\n", "    g(u);\n"])
    ret = rng.choice(["void", "void", "s32"])
    return f"{ret} {name}(u8 *p, u8 *out, void *arg0) {{\n{decl}" + "".join(body) + tail + "}\n"


def args(rng):
    name = rng.choice(["f", "f", "func_80001"])
    return [source(rng, name), name if rng.random() < .95 else "nope"]


FUNCTIONS = {"conditional_store_arms_repairs.variants": args}
