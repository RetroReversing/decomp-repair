"""Generators for observed_repairs (tests/module_diff.py)."""
NAME = "func_80001234"
HEX = ["0x3DCCCCCD", "0x3f000000", "0x3F800000", "0X40000000", "0x12345678", " 0x40000000 "]


def variants(rng):
    lines = []
    protos = []
    name = rng.choice([NAME, NAME, NAME, "__d_to_ull", "__ll_mod"])
    for _ in range(rng.randint(1, 5)):
        k = rng.random()
        if k < .2:
            lhs = rng.choice(["x", "p->flags", "a.b", "arr[3]", "p -> q . r"])
            rhs = lhs if rng.random() < .85 else "y"
            lines.append("    %s = %s %s %s;" % (lhs, rhs, rng.choice("|&^"), rng.choice(["0x10", "7", "0XFF"])))
        elif k < .45:
            n = rng.choice(["n", "count"])
            i = rng.choice(["i", "j"])
            lines.append("    if (%s != 0) {\n        for (%s = 0; %s < %s; %s++) {\n            g();\n        }\n    }" % (
                n, i, i, n if rng.random() < .85 else "m", i))
            if rng.random() < .3:
                lines.append("    h();")
        elif k < .7:
            c = rng.choice(["foo", "bar", "baz"])
            nargs = rng.randint(1, 3)
            args = [rng.choice(HEX + ["a", "b"]) for _ in range(nargs)]
            lines.append("    %s(%s);" % (c, ", ".join(args)))
            if rng.random() < .85:
                protos.append("%s %s(%s);" % (rng.choice(["s32", "void", "extern int", "extern s32"]), c, ", ".join(
                    rng.choice(["s32", "int", "u32", "unsigned int", "f32"]) for _ in range(nargs if rng.random() < .85 else nargs + 1))))
        elif k < .85:
            lines.append("    if (c) {\n        return 5;\n    }")
        else:
            lines.append("    x = 1;")
    end = rng.choice(["    return 5;", "    return -1;", "    return 5;", "    y = 2;"])
    if rng.random() < .1:
        lines.append("    L: ;" if rng.random() < .5 else "    switch (q) { }")
    if rng.random() < .05:
        lines.append("    volatile int z;")
    src = "\n".join(protos) + "\ns32 %s(s32 c) {\n%s\n%s\n}\n" % (name, "\n".join(lines), end)
    return [src, name if rng.random() < .95 else "zz"]


FUNCTIONS = {"observed_repairs.variants": variants}
