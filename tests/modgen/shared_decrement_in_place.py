"""Generators for shared_decrement_in_place (tests/module_diff.py): `n - K + A;` statements sharing one local."""
from .wave5_l_common import wrap

NAME = "func_80001234"
CONSTS = ["0x80000000", "0xA0000000", "0x1000", "4", "0x20U"]
KS = ["1", "1", "1", "2", "0x1", "1u", "01", "4"]


def make(rng):
    body = ["    s32 n;", "    s32 m;", "    u32 t[8];"] if rng.random() < .9 else []
    if rng.random() < .5:
        body.append("    n = foo();")
    local = "n"
    k = rng.choice(KS)
    loop = rng.random() < .12
    stmts = []
    for i in range(rng.choice([1, 2, 2, 3, 3])):
        kk = k if rng.random() < .9 else rng.choice(KS)
        who = local if rng.random() < .9 else "m"
        stmts.append("    t[%d] = %s %s %s + %s;" % (i * 2, who, "-", kk, rng.choice(CONSTS)))
        if rng.random() < .15:
            stmts.append("    foo(%s);" % local)
    c = rng.random()
    if c < .15:
        stmts.insert(1, "    if (x) {\n        y = 1;\n    }")
    if loop:
        stmts = [rng.choice(["    while (n)", "    for (;;)", "    do", "    for (i = 0; i < 3; i++)"]) + " {"] + stmts + ["    }"]
    body += stmts
    c = rng.random()
    if c < .25:
        body.append("    n = 5;")
    elif c < .4:
        body.append("    foo(n);")
    elif c < .45:
        body.append("    goto done;")
    elif c < .5:
        body.append("    while;")
    src = wrap(rng, NAME, "\n".join(body))
    return [src, NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"shared_decrement_in_place.variants": make}
