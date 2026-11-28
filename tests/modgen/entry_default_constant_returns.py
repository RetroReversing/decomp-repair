"""Generators for entry_default_constant_returns (tests/module_diff.py)."""
NAME = "func_80001234"


def variants(rng):
    ind = rng.choice(["    ", "  ", "\t"])
    v, e = rng.choice([("var_v0", "var_v0_entry"), ("r", "d")])
    num = lambda: rng.choice(["0", "1", "-1", "0x10", "2U", "5"])
    lines = ["%ss32 %s;" % (ind, v)]
    if rng.random() < .9:
        lines.append("%ss32 %s;" % (ind, e))
    lines.append("%s%s = %s;" % (ind, e, num()) if rng.random() < .9 else "%s%s = f();" % (ind, e))
    for i in range(rng.randint(1, 3)):
        if rng.random() < .8:
            lines.append("%sif (c%d) {\n%s    f(%d);\n%s    %s = %s;\n%s}" % (ind, i, ind, i, ind, v, num(), ind))
        else:
            lines.append("%sif (c%d) {\n%s    %s = %s;\n%s    g();\n%s}" % (ind, i, ind, v, num(), ind, ind))
    if rng.random() < .1:
        lines.append("%sx = %s;" % (ind, e))
    if rng.random() < .1:
        lines.insert(3, "%s%s = %s;" % (ind, rng.choice(["z", "w"]), num()))
    lines.append("%sreturn %s;" % (ind, v if rng.random() < .93 else "other"))
    src = "s32 %s(s32 c0) {\n%s\n}\n" % (NAME, "\n".join(lines))
    return [src, NAME if rng.random() < .95 else "zz"]


FUNCTIONS = {"entry_default_constant_returns.variants": variants}
