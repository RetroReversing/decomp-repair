"""Generators for irregular_case_repairs.variants (tests/module_diff.py): switches with empty `case K: break;`."""


def variants(rng):
    out = ["void func(s32 x)\n{\n"]
    for _ in range(rng.randint(1, 2)):
        out.append("    switch (%s) {\n" % rng.choice(["x", "(x & 3)", "x + (y)"]))
        ncases = rng.randint(1, 6)
        for k in range(ncases):
            r = rng.random()
            if r < .4:
                out.append("    case %d:%s\n        break;%s\n" % (k, rng.choice(["", " /* irregular */", " // c"]), rng.choice(["", " /* x */"])))
            elif r < .5:
                out.append("    case %d: break;\n" % k)
            elif r < .6:
                out.append("    case %d:\n" % k)  # falls through
            elif r < .75:
                out.append("    case %d:\n        y = %d;\n        return;\n" % (k, k))
            else:
                out.append("    case %d:\n        y = %d;\n        break;\n" % (k, k))
        if rng.random() < .25:
            out.append("    default:\n        y = 9;\n        break;\n")
        out.append("    }\n")
    out.append("}\n")
    src = "".join(out)
    if rng.random() < .1:
        src = "void other(void) { switch (a) { case 1: break; } }\n" + src
    return [src, "func" if rng.random() < .95 else "nope"]


FUNCTIONS = {"irregular_case_repairs.variants": variants}
