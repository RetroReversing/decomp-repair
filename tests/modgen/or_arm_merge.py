"""Generators for or_arm_merge (tests/module_diff.py): else-if ladders whose arms share a body, with volatile externs."""
from . import common

CONDS = ["a == 0", "a == 1", "x > 3", "f == 0.0f", "f == 360.0f", "a && b", "(a < 2)", "p->x", "a = 1", "a ? b : c", "g(a, b)", "x,y",
         "a < b", "a == 0 || b", "!c", "  d  "]
BODIES = ["dir = 1;", "{ dir = 1; }", "{\n        dir = 1;\n    }", "return 2;", "x++;", "{ return; }", "dir  =  1;", "dir = 2;", "case 1: break;", "{ int t; t = 1; }",
          "if (z) q = 1;", "static int s;", "{ }", "lab: x = 1;", "foo(1, 2);"]


def ladder(rng, ind):
    body = rng.choice(BODIES[:7] * 3 + BODIES)
    n = rng.randint(1, 4)
    out = []
    for i in range(n):
        b = body if rng.random() < .85 else rng.choice(BODIES)
        sp = rng.choice([" ", "\n" + ind, " ", "  "])
        head = f"if ({rng.choice(CONDS)})" if i == 0 else f"{sp}else if ({rng.choice(CONDS)})"
        out.append(f"{head} {b}" if rng.random() < .8 else f"{head}\n{ind}    {b}")
    if rng.random() < .25:
        out.append(f" else {rng.choice(BODIES[:3])}")
    return ind + "".join(out)


def source(rng):
    out = []
    if rng.random() < .6:
        out.append(rng.choice(["extern volatile int g;", "extern volatile float f;", "extern unsigned volatile int h;", "volatile int k;", "extern int volatile x;"]))
    out.append("void f(void) {")
    for _ in range(rng.randint(1, 4)):
        out.append(ladder(rng, rng.choice(["    ", "    ", "\t"])))
        if rng.random() < .2:
            out.append(common.c_text(rng, 3))
    out.append("}")
    if rng.random() < .1:
        out.append("void g(void) { if (a) x = 1; else if (b) x = 1; }")
    return "\n".join(out)


def variants(rng):
    s = source(rng)
    if rng.random() < .03:
        s = s.replace("else", "elze")
    return [s, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"or_arm_merge.variants": variants}
