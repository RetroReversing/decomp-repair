"""Generators for global_copy_forward (tests/module_diff.py)."""
from .wave3_m_common import NAME

TYPES = ["s32", "u32", "s16", "int", "unsigned int"]


def variants(rng):
    g = rng.choice(["G", "D_80001000", "count"])
    g2 = "H"
    t = rng.choice(["s0", "temp_v0", "t"])
    loc = rng.choice(["stamp", "cur", "L"])
    pre = "extern %s %s;\n" % (rng.choice(TYPES), g)
    if rng.random() < .5:
        pre += "extern s32 %s;\n" % g2
    if rng.random() < .1:
        pre = ""
    if rng.random() < .05:
        pre += "extern s32 %s;\n" % loc
    lines = []
    lines.append("    s32 %s;" % t)
    if rng.random() < .8:
        lines.append("    s32 %s;" % loc)
    lines.append("    %s = %s + 1;" % (t, g))
    lines.append("    %s = %s;" % (g, t))
    if rng.random() < .04:
        lines.append("    %s = %s;" % (g, rng.choice([t, "0"])))
    if rng.random() < .08:
        lines.append("    %s = 5;" % t)
    lines.append("    %s = %s;" % (loc, t))
    if rng.random() < .06:
        lines.append("    %s = 3;" % loc)
    if rng.random() < .2:
        lines.append("    %s = %s;" % (rng.choice(["x", "y"]), t))
    if rng.random() < .08:
        lines.append("    foo();")
    if rng.random() < .05:
        lines.append("    p = &%s;" % rng.choice([g, loc]))
    if rng.random() < .04:
        lines.append("    %s++;" % g)
    use = rng.choice(["    for (i = 0; i < 4; i++) {\n        if (p->f != %s) p->f = %s;\n    }" % (loc, loc),
                      "    x = %s + 2;" % loc, "    // %s\n    y = 1;" % loc, "    z = %s;" % t])
    if rng.random() < .9:
        lines.append(use)
    body = "\n".join(lines)
    src = pre + "void %s(void) {\n%s\n}\n" % (NAME, body)
    return [src, NAME if rng.random() < .95 else "nothere"]


FUNCTIONS = {"global_copy_forward.variants": variants}
