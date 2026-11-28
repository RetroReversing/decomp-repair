"""Generators for narrowed_only_local (tests/module_diff.py): a word local read once into a narrower variable."""
from .wave5_l_common import wrap

NAME = "func_80001234"


def make(rng):
    body = ["    s16 angle;", "    u8 low;"]
    wides = []
    for k in range(rng.randint(1, 4)):
        t = rng.choice(["s32", "s32", "u32", "int", "s16", "float"])
        wides.append("t%d" % k)
        body.append("    %s t%d;" % (t, k))
    for w in wides:
        c = rng.random()
        body.append("    %s = %s;" % (w, rng.choice(["foo()", "arg0 + 1", "bar(1)"])))
        if c < .5:
            body.append("    %s = %s %s %s;" % (rng.choice(["angle", "low", "other"]), w, rng.choice(["-", "+", "-", "*", "/", ">>"]), rng.choice(["spread", "3", "(a + b)", "foo(1)", "p->q", "x[2]"])))
        elif c < .65:
            body.append("    angle = spread - %s;" % w)
        elif c < .75:
            body.append("    angle = %s;\n    low = %s;" % (w, w))
        elif c < .85:
            body.append("    foo(&%s);" % w)
        elif c < .92:
            body.append("    angle = (%s + 1) - 2 + (p->%s);" % (w, rng.choice(["a", "b"])))
        else:
            body.append("    %s = angle + 1;" % w)
    src = wrap(rng, NAME, "\n".join(body))
    return [src, NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"narrowed_only_local.variants": make}
