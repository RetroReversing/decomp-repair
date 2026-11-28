"""Generators for product_temporary_repairs (tests/module_diff.py): a record offset named once and staged again."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"


def make(rng):
    idx = rng.choice(["idx", "i", "arg1"])
    k = rng.choice(["0x1a0", "0X1A0", "0x1A0", "416", "0x28", "12"])
    body = []
    for _ in range(rng.randint(1, 5)):
        c = rng.random()
        k2 = k if rng.random() < .8 else rng.choice(["0x20", "416", "0x1a0"])
        if c < .3:
            body.append("    %sarg0 = %s * %s;" % (rng.choice(["", "s32 ", "  "]), idx, k2))
        elif c < .65:
            body.append("    handle = *(s32 *)(D_8010D734 + %s * %s);" % (idx, k2))
        elif c < .75:
            body.append("    handle = D_8010D734[%s * %s];" % (idx, k2))
        elif c < .82:
            body.append("    return %s * %s;" % (idx, k2))
        elif c < .9:
            body.append("    foo(%s * %s);" % (idx, k2))
        else:
            body.append(rng.choice(["    arg0 = %s*%s;" % (idx, k2), "    if (x + %s * %s > 3) { y = 1; }" % (idx, k2), "    x = y - %s * %s;" % (idx, k2)]))
        body += noise(rng, rng.randint(0, 1))
    src = wrap(rng, NAME, "\n".join(body))
    return [src, NAME if rng.random() < .95 else "other"] + ([rng.choice([0, 1, 2, 4, 6])] if rng.random() < .3 else [])


FUNCTIONS = {"product_temporary_repairs.variants": make}
