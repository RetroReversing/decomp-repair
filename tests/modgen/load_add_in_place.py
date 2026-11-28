"""Generators for load_add_in_place (tests/module_diff.py): `p = ((u8 *) (*((void **) (rec + 0x3C)))) + i * 6;` arms."""
from .wave5_l_common import wrap

NAME = "func_80001234"
LOADS = ["*((void **) (((u8 *) rec) + 0x3C))", "*(s32 **)(rec + 4)", "rec->tab", "*(u8 **) (a + b)", "*( void * *)(rec)"]
CASTS = ["u8 *", "(u8 *)", "void **", "unsigned char *", "s32 * *", "int"]
RESTS = ["i * 6", "p", "i * 6 + p", "8", "(i << 2)", "q->f"]


def stmt(rng):
    v = rng.choice(["p", "q", "arg1"])
    cast = rng.choice(CASTS[:5])
    load = rng.choice(LOADS)
    inner = "(%s) (%s)" % (cast, load) if rng.random() < .85 else "(%s) %s" % (cast, load)
    outer = ("((%s))" % inner) if rng.random() < .3 else "(%s)" % inner
    return "    %s = %s + %s;" % (v, outer, rng.choice(RESTS))


def make(rng):
    body = []
    for _ in range(rng.randint(1, 5)):
        c = rng.random()
        if c < .7:
            body.append(stmt(rng))
        elif c < .85:
            body.append("    x = (y) + 1;")
        else:
            body.append(rng.choice(["    if (a) {", "    }", "    foo(p);", "    z = q;"]))
    if rng.random() < .1:
        body.insert(0, "    p = (u8 *) 0;")
    src = wrap(rng, NAME, "\n".join(body))
    return [src, NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"load_add_in_place.variants": make}
