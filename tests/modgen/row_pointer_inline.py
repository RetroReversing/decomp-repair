"""Generators for row_pointer_inline (tests/module_diff.py): `p = TABLE[i];` then reads `p[k]`."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"


def make(rng):
    v, tb = rng.choice([("tint", "D_800A9480"), ("row", "tab"), ("p", "D_8014")])
    ix = rng.choice(["D_80140148", "i", "i + 1", "foo(i)", "i++", "k = 2", "a[b]", "x >= 3"])
    body = []
    decl = rng.random() < .6
    if rng.random() < .5:
        body.append("    u8 *%s;" % v)
    body.append(("    u8 *%s = %s[%s];" if decl else "    %s = %s[%s];") % ((v, tb, ix) if decl else (v, tb, ix)) if rng.random() < .95 else "    %s = %s[%s] ;" % (v, v, ix))
    for _ in range(rng.randint(0, 2)):
        body.append("    " + rng.choice(["stack[%d] = 1;" % rng.randint(0, 3), "i = 3;", "foo(1);", "D_80140148 = 2;", "%s = 0;" % tb, "if (i) { x = 1; }"]))
    n = rng.randint(1, 3)
    for k in range(n):
        body.append("    " + rng.choice(["out[%d] = %s[%d];" % (k, v, k), "x += %s[%d] * 2;" % (v, k), "x = %s[%d];" % (v, k)]))
    if rng.random() < .15:
        body.append("    y = *%s;" % v)
    if rng.random() < .1:
        body.append("    %s++;" % v)
    body += noise(rng, rng.randint(0, 1))
    return [wrap(rng, NAME, "\n".join(body)), NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"row_pointer_inline.variants": make}
