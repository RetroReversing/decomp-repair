"""Generators for default_neighbour_case (tests/module_diff.py)."""
NAME = "func_80001234"


def switch(rng, depth=0):
    n = rng.randint(1, 4)
    base = rng.choice([0, 1, 2, 2, 5, 0x10, 16])
    vals = sorted(rng.sample(range(base, base + 8), n))
    lab = lambda v: rng.choice(["%d" % v, "0x%X" % v, "0x%x" % v]) if rng.random() > .02 else rng.choice(["010", "00", "0"])
    arms = ["case %s:\n        x = %d;\n        break;" % (lab(v), v) for v in vals]
    if rng.random() < .15:
        arms.insert(0, "case %d: case %d:\n        y = 1;" % (vals[0] - 1, vals[0] - 2))
    if depth == 0 and rng.random() < .1:
        arms.append("case 9:\n        " + switch(rng, 1))
    default = "default:\n        x = 0;"
    if rng.random() < .15:
        arms.insert(0, default)
    elif rng.random() < .85:
        arms.append(default)
    ind = rng.choice(["    ", "\t", "", "    x = 1; "])
    arms = [ind + a for a in arms]
    return "switch (v) {\n%s\n    }" % "\n".join(arms)


def variants(rng):
    sw = [switch(rng) for _ in range(rng.randint(0, 3))]
    src = "void %s(int v) {\n    int x, y;\n%s\n}\n" % (NAME, "\n".join("    " + s for s in sw))
    if rng.random() < .05:
        src = "/* switch (v) { case 3: case 4: default: } */\n" + src
    return [src, NAME if rng.random() < .95 else "zz"]


FUNCTIONS = {"default_neighbour_case.variants": variants}
