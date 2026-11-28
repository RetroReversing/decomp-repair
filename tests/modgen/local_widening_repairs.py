"""Generators for local_widening_repairs (tests/module_diff.py): byte/halfword locals with large arithmetic or conversions."""
from .wave5_l_common import wrap

NAME = "func_80001234"
TYPES = ["s8", "u8", "s16", "u16", "char", "unsigned char", "signed short", "unsigned  short", "short", "s32", "int", "float"]
RHS = ["x + 300", "x * 40000", "0x1234", "70000", "100", "(x + 100000)", "((200 + y))", "sizeof(int) + 500", "p->f + 70000", "foo(300)",
       "(s16)x + 3", "x << 12", "0xFFFFu", "255", "128 + x", "y - 40000", "(300)", "x"]


def make(rng):
    body, names = [], []
    for k in range(rng.randint(1, 4)):
        t = rng.choice(TYPES)
        names.append("v%d" % k)
        body.append("    %s v%d;" % (t, k))
    for n in names:
        for _ in range(rng.randint(1, 3)):
            c = rng.random()
            if c < .5:
                body.append("    %s = %s;" % (n, rng.choice(RHS)))
            elif c < .65:
                body.append("    y = %s << %s;" % (n, rng.choice(["8", "16", "4", "0x10", "20"])))
            elif c < .8:
                body.append("    z = (%s)%s;" % (rng.choice(["s16", "u16", "short", "unsigned short", "int"]), n))
            elif c < .9:
                body.append("    foo(&%s);" % n)
            else:
                body.append("    %s == 3;" % n)
    src = wrap(rng, NAME, "\n".join(body))
    return [src, NAME if rng.random() < .95 else "other"]


def large(rng):
    return [rng.choice(RHS), rng.choice([127, 255, 32767, 65535, 100])]


FUNCTIONS = {"local_widening_repairs.variants": make, "local_widening_repairs.large_arithmetic": large}
