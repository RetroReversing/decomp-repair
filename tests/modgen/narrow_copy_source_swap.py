"""Generators for narrow_copy_source_swap: `N = E; W = N;` with a narrow and a wide local."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"


def make(rng):
    nt = rng.choice(["s16", "u16", "s8", "u8", "short", "char", "unsigned char", "unsigned short", "s32"])
    wt = rng.choice(["s32", "u32", "int", "long", "unsigned", "unsigned int", "s16"])
    n, w = ("t", "v") if rng.random() < .93 else ("t", "t")
    reg = rng.choice(["", "", "register "])
    body = ["    %s%s %s;" % (reg, nt, "t"), "    %s%s v;" % (rng.choice(["", "register "]), wt)]
    if rng.random() < .1:
        body.pop(rng.randint(0, 1))
    body += noise(rng, rng.randint(0, 1))
    expr = rng.choice(["arg0 + arg1", "foo(arg0)", "arg0 * 3", "t + 1", "v", "(s16) arg0"])
    sep = rng.choice(["\n", "\n", " \n"])
    body.append("    %s = %s;%s    %s = %s;" % (n, expr, sep, w, n if rng.random() < .95 else "arg1"))
    for _ in range(rng.randint(0, 3)):
        c = rng.random()
        if c < .25:
            body.append("    if (v < 5) { bar(); }")
        elif c < .45:
            body.append("    x = v & %s;" % rng.choice(["0xFF", "0xffff", "0x1FF", "255", "017", "0", "00", "65536"]))
        elif c < .6:
            body.append("    x = (s16)v;")
        elif c < .7:
            body.append("    v = 4;")
        elif c < .8:
            body.append("    x = t.v;")
        else:
            body += noise(rng, 1)
    return [wrap(rng, NAME, "\n".join(body)), NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"narrow_copy_source_swap.variants": make}
