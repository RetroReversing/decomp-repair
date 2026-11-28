"""Generators for twin_store_hoist_unwrap: record stores `*((s16 *)(p + 0x4E)) = v;` with a repeated value, and do/while(0) scopes."""

TYPES = ["s16", "u16", "s32", "u8", "f32", "int", "char"]


def args(rng):
    base = rng.choice(["p", "obj", "q"])
    vals = [rng.choice(["v", "v", "v", "arg1", "w + 1", "*q", "foo(v)", "0", "temp"]), rng.choice(["v", "arg1", "temp"])]
    lines = []
    for _ in range(rng.randint(2, 7)):
        t = "s16" if rng.random() < .85 else rng.choice(TYPES)
        off = rng.choice([0x4C, 0x4E, 0x50, 0x52, 0x54, 0x4E, 0x50, 0, 4, 8])
        o = hex(off) if rng.random() < .7 else str(off)
        b = base if rng.random() < .95 else "other"
        v = vals[0] if rng.random() < .75 else vals[1]
        lines.append(f"*(({t} *)({b} + {o})) = {v};")
        if rng.random() < .1:
            lines.append("x = 1;")
    ind = "    "
    body = "\n".join(ind + l for l in lines)
    if rng.random() < .6:
        body = ind + "do {\n" + body + "\n" + ind + "} while (0);"
        if rng.random() < .3:
            body = ind + "do { " + rng.choice(["break;", "a();"]) + " } while (0);\n" + body
    decls = ind + "s32 v;\n" + ind + "s32 temp;\n" + (ind + "s32 w;\n" if rng.random() < .8 else "")
    if rng.random() < .2:
        decls += ind + "s32 *q = &v;\n"
    src = "void func_80001(s32 *p, s32 *obj, s32 arg1) {\n" + decls + body + "\n}\n"
    return [src, rng.choice(["func_80001"] * 9 + ["other"]), ""]


FUNCTIONS = {"twin_store_hoist_unwrap.variants": args}
