"""Generators for or_arm_split: `if (a || b) { S }` blocks."""
from . import common

CONDS = ["a == 0 || a == 1", "x || y || z", "f(a || b) || c", "p == 1 ? q || r : s", "a || b, c", "a[0 || 1] || b", "(a || b)", "a == 0 || (b || c)", "a|| b", "a | b"]
BODIES = ["x = 1;", "return 0;", "y++; z--;", "g(a);", "L: x = 2;", "case 1: x = 2;", "static int q;", "x = 1; /* || */", "s = \"||\";", "{ x = 3; }", "default: break;", "a ? b : c;"]


def block(rng, ind):
    cond = rng.choice(CONDS)
    body = "\n".join(f"{ind}    {rng.choice(BODIES)}" for _ in range(rng.randint(0, 3)))
    if rng.random() < .05:
        body += "\n" + ind + "    " + "x = 1; " * 70
    tail = rng.choice(["", "", " else { w = 1; }", " else if (k) { w = 2; }"])
    sep = rng.choice([" ", "\n" + ind, "", "  "])
    r = rng.random()
    if r < .08:
        return f"{ind}if ({cond}) x = 1;"
    return f"{ind}if ({cond}){sep}{{\n{body}\n{ind}}}{tail}"


def source(rng):
    out = ["void f(void) {"]
    for _ in range(rng.randint(1, 6)):
        ind = "    "
        b = block(rng, ind)
        if rng.random() < .15:
            b = f"{ind}while (m) {{\n" + b + f"\n{ind}}}"
        out.append(b)
        if rng.random() < .2:
            out.append("    " + common.c_text(rng, 3))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["z"])]


FUNCTIONS = {"or_arm_split.variants": variants}
