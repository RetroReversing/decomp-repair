"""Generators for rotated_cursor_inline (tests/module_diff.py): `cursor = base;` ... `cursor = base + i;` loops."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"


def make(rng):
    cur, base, i = rng.choice([("cursor", "base", "i"), ("p", "arr", "n"), ("c", "b", "j")])
    ty = rng.choice(["s32 *", "u8 *", "char*", "unsigned char *", "s32"])
    good = rng.random() < .75
    ty2 = ty if good or rng.random() < .8 else "u16 *"
    body = ["    %s %s;" % (ty, cur) if good or rng.random() < .95 else "    %s;" % cur, "    s32 %s;" % i]
    pre = "    %s = %s;" % (cur, base) if good or rng.random() < .8 else "    %s = other;" % cur
    init = "    %s = 0;" % i if good or rng.random() < .8 else rng.choice(["    %s = 1;" % i, "    %s += 0;" % i])
    body += [init, pre] if good or rng.random() < .85 else [pre, init]
    reads = ["foo(*%s);" % cur, "x = %s[1];" % cur, "*%s = 3;" % cur, "bar(%s);" % cur]
    loop = ["    do {", "        " + rng.choice(reads if good else reads + ["y = &%s;" % cur, "bar(%s);" % base])]
    if rng.random() < .3:
        loop.append("        " + rng.choice(reads))
    loop.append(rng.choice(["        %s++;" % i, "        %s += 1;" % i, "        ++%s;" % i]) if good or rng.random() < .85 else "        %s = 0;" % cur)
    loop.append("        %s = %s + %s;" % (cur, base, i) if good or rng.random() < .8 else
                rng.choice(["        %s = %s + 1;" % (cur, base), "        %s += %s;" % (cur, i), "        %s = %s+ %s ;" % (cur, base, i)]))
    if not good and rng.random() < .15:
        loop.append("        %s = %s;" % (base, cur))
    loop.append("    } while (%s < 4);" % i)
    body += loop
    body += noise(rng, rng.randint(0, 1)) if not good else []
    src = wrap(rng, NAME, "\n".join(body), args="%s %s" % (ty2, base) if good or rng.random() < .7 else "s32 arg0")
    return [src, NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"rotated_cursor_inline.variants": make}
