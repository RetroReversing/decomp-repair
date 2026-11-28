"""Generators for identical_arm_collapse_repairs (tests/module_diff.py): `if (c) { S } else { S }` with equal arms."""
from . import common


def arm(rng):
    return rng.choice(["g();", "x = 1;\n        y = 2;", "x  =  1 ;", "return;", "a->b = c;", "g(1);\n\n        h(2);", ""])


def ifelse(rng, ind, depth=0):
    cond = rng.choice(["temp", "a == b", "(s8) x", "f(x)", "x = 1", "x++", "a <= b", "(u16) k", "!p"])
    a = arm(rng)
    b = a if rng.random() < .7 else rng.choice([arm(rng), a.replace("x", "z"), " ".join(a.split())])
    if depth < 2 and rng.random() < .25:
        inner = ifelse(rng, ind + "    ", depth + 1)
        a, b = inner, (inner if rng.random() < .8 else arm(rng))
    return f"{ind}if ({cond}) {{\n{ind}    {a}\n{ind}}} else {{\n{ind}    {b}\n{ind}}}\n"


def variants(rng):
    ind = rng.choice(["    ", "  ", "\t"])
    parts = []
    for _ in range(rng.randint(1, 3)):
        p = ifelse(rng, ind)
        r = rng.random()
        if r < .2:
            p = f"{ind}if (q) x = 0;\n{ind}else " + p.lstrip()
        elif r < .3:
            p = f"{ind}while (n) " + p.lstrip()
        parts.append(p)
        if rng.random() < .3:
            parts.append(common.c_text(rng, 4) + "\n")
    src = "void f(void) {\n" + "".join(parts) + "}\n"
    if rng.random() < .05:
        src = "#define A 1\n" + src.replace("void f(void) {", "void f(void) {\n#if A", 1)
    return [src, rng.choice(["f"] * 9 + ["zz"])]


FUNCTIONS = {"identical_arm_collapse_repairs.variants": variants}
