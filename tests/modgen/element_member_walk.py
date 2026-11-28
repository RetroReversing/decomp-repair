"""Generators for element_member_walk: `for (m = 0; ...) tri->v[m].s` loops over a member array or a pointer."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"


def make(rng):
    member = rng.random() < .7
    base = rng.choice(["tri->v", "tri.v", "arr"]) if member else rng.choice(["arr", "pts"])
    pre = ""
    if rng.random() < .93:
        if "." in base or "->" in base:
            pre = "typedef struct { %s v[3]; } T;\n" % rng.choice(["Vtx", "Vtx", "s16"])
            if rng.random() < .1:
                pre += "typedef struct { u8 v[]; } U;\n"
        else:
            pre = "extern %s *%s;\n" % (rng.choice(["Vtx", "Pt"]), base)
            if rng.random() < .1:
                pre += "extern Foo *%s;\n" % base
    i = rng.choice(["m", "i"])
    cond = rng.choice([" %s < 3" % i, " %s < n" % i, ""])
    step = rng.choice(["%s++" % i, "++%s" % i, "%s += 2" % i, "j++"])
    inner = []
    for _ in range(rng.randint(1, 3)):
        c = rng.random()
        if c < .5:
            inner.append("        if (w < %s[%s].s || h < %s[%s].t) { bar(); }" % (base, i, base, i))
        elif c < .65:
            inner.append("        x = %s[ %s ].s;" % (base, i))
        elif c < .75:
            inner.append("        y = other[%s].s;" % i)
        elif c < .85:
            inner.append("        z = %s;" % i)
        else:
            inner += ["    " + n for n in noise(rng, 1)]
    ind = rng.choice(["    ", "    ", "\t"])
    loop = "%sfor (%s = 0;%s; %s) {\n%s\n%s}" % (ind, i, cond, step, "\n".join(inner), ind)
    if rng.random() < .1:
        loop += "\n" + loop
    src = wrap(rng, NAME, "    s32 %s;\n%s" % (i, loop), pre=pre)
    if rng.random() < .04:
        src += "extern s32 repair_walk;\n"
    return [src, NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"element_member_walk.variants": make}
