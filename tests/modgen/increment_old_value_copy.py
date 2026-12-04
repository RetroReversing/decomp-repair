"""Generators for increment_old_value_copy: a loaded value stored plus a constant and tested afterwards."""


def fn(rng):
    ty = rng.choice(["s32", "s32", "u32", "int", "unsigned int", "s16", "u8"])
    t = rng.choice(["t", "temp_v0"])
    lhs = rng.choice(["M2C_FIELD(p, s32 *, 0x8C)", "D_80001000", "p->count", "*q"])
    load = rng.choice([f"{t} = {lhs};", f"{t} = D_80002000;", f"{t} = func_1(p);", f"{t} = 5;", f"{t} = {t} + 1;"])
    mid = rng.choice(["", "", "", "    x = 1;\n", f"    if (x) {{ {t} = 2; }}\n", "    y = 2;\n    z = 3;\n", "    func_2();\n"])
    k = rng.choice(["1", "1", "0x10", "2U", "5"])
    sums = rng.choice([f"{t} + {k}", f"{t} + {k}", f"{k} + {t}", f"{t} - {k}", f"(s32) ({t} + {k})", f"({t} + {k})", f"{t} * 2"])
    store = f"    {lhs} = {sums};\n"
    uses = rng.choice([f"    if ({t} >= 0xB) {{\n        func_3();\n    }}\n", f"    D_3 = {t};\n", "", f"    {t} = 9;\n", f"    D_4 = {t};\n    D_5 = {t};\n", "lbl:\n    func_4();\n",
                       f"    if (x) {{ D_6 = {t}; }}\n"])
    pre = ""
    if rng.random() < .15:
        pre = f"    u = {t};\n"
        uses = f"    D_7 = u;\n"
    decl = f"    {ty} {t};\n" + ("    s32 u;\n" if pre or rng.random() < .1 else "") + ("    s32 other;\n" if rng.random() < .3 else "")
    if rng.random() < .05:
        decl += f"    s32 *r = &{t};\n"
    return f"void f(s32 *p, s32 *q, s32 x, s32 y, s32 z) {{\n{decl}    {load}\n{pre}{mid}{store}{uses}}}\n"


def args(rng):
    src = fn(rng)
    if rng.random() < .05:
        src = src.replace("    s32 u;", "    volatile s32 u;")
    return [src, "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"increment_old_value_copy.variants": args}
