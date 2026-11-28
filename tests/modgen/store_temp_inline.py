"""Generators for store_temp_inline (tests/module_diff.py): `T = expr;` followed by one store reading T several times."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"


def make(rng):
    t = rng.choice(["temp", "t", "idx"])
    ty = rng.choice(["s32", "u8 *", "unsigned int", "s16", "u8*", "signed char", "u32 *", "void *"])
    body = ["    %s %s;" % (ty, t) if rng.random() < .93 else "    %s;" % ty]
    body += noise(rng, rng.randint(0, 1))
    expr = rng.choice(["(idx * 8) + *(u8 **)(base + 4)", "a + b", "foo(a)", "a++", "x = 3", "a == b", "a <= b", "(a) + [b]"
                       , "*(s32 *)(p + 8)", "a - 1"])
    sep = rng.choice(["\n", "\n", "\n", " ", "\n\n"])
    body.append("    %s = %s;%s" % (t, expr, sep) if sep != " " else "    %s = %s; " % (t, expr))
    uses = rng.randint(1, 3)
    rhs = rng.choice([" | ", " + ", ", "]).join(rng.choice(["%s", "(%s >> 8)", "%s.x", "p->%s", "x%s"]).replace("%s", t) if rng.random() < .85 else "%s" % t for _ in range(uses))
    left = rng.choice(["*(u16 *)(counter * 4 + base)", "arr[%s]" % (t if rng.random() < .1 else "i"), "*p", "q == 1"])
    body.append("    %s = %s;" % (left, rhs) if rng.random() < .9 else "    %s == %s;" % (left, rhs))
    if rng.random() < .15:
        body.append("    foo(%s);" % t)
    if rng.random() < .05:
        body.append("    asm(\"nop\");")
    body += noise(rng, rng.randint(0, 2))
    src = wrap(rng, NAME, "\n".join(body))
    return [src, NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"store_temp_inline.variants": make}
