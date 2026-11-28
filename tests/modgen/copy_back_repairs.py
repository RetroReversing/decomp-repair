"""Generators for copy_back_repairs (tests/module_diff.py): copies `A = B;` and adjacent sets `X = E; X = R(X);`."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"


def make(rng):
    body = ["    s32 p;", "    s32 q;", "    register s32 r;", "    s32 x;"]
    if rng.random() < .15:
        body.append("    s32 p2;")
    for _ in range(rng.randint(1, 4)):
        c = rng.random()
        if c < .3:
            a, b = rng.choice([("q", "p"), ("p", "q"), ("r", "p"), ("p", "p"), ("x", "arr")])
            body.append("    %s = %s;" % (a, b))
        elif c < .75:
            e = rng.choice(["x * 0xE8", "arr[1]", "foo(x)", "x++", "p + 1", "(a) | b"])
            r = rng.choice(["p + base", "(s8) p * 3", "p + p", "base", "bar(p)", "p"])
            sep = rng.choice(["\n    ", " ", "\n", "\n    /* c */ "])
            body.append("    p = %s;%sp = %s;" % (e, sep, r))
        else:
            body += noise(rng, 1)
        if rng.random() < .3:
            body.append("    q = p;")
    if rng.random() < .05:
        body.append("    asm(\"nop\");")
    return [wrap(rng, NAME, "\n".join(body)), NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"copy_back_repairs.variants": make}
