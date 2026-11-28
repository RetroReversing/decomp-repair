"""Generators for caller_save_slot_drop (tests/module_diff.py): m2c-shaped bodies with caller-save round trips."""
from .wave3_m_common import func

TYPES = ["s32", "u32", "int", "unsigned int", "register s32", "u8", "f32", "short"]
NAMES = ["mask", "slot", "copy", "slot_a", "slot_b", "a", "b", "i", "tmp"]


def variants(rng):
    names = rng.sample(NAMES, rng.randint(3, 7))
    decl = ""
    for n in names:
        if rng.random() < .92:
            decl += "  %s %s;\n" % (rng.choice(TYPES), n) if rng.random() < .93 else "  %s %s, y;\n" % (rng.choice(TYPES), n)
    body = decl
    value = names[0]
    body += "  %s = *p & 0xFF;\n" % value
    slots = names[1:3]
    for sl in slots:
        if rng.random() < .85:
            body += "  %s = %s;\n" % (sl, value if rng.random() < .8 else names[-1])
    copy = names[2 % len(names)]
    if rng.random() < .8:
        body += "  %s = %s;\n" % (copy, value)
    inner = ""
    for sl in slots:
        v = rng.choice([copy, value, names[-1]])
        if rng.random() < .9:
            inner += "    %s = %s;\n" % (sl, v)
        if rng.random() < .3:
            inner += "    %s = %s;\n" % (rng.choice(names), rng.choice(names))
        if rng.random() < .9:
            inner += "    %s = %s;\n" % (v, sl)
    inner += rng.choice(["    g(i);\n", "    g(%s);\n" % rng.choice(names), "    %s = 3;\n" % copy, "    %s++;\n" % rng.choice(names), "    %s += 2;\n" % value, ""])
    body += "  for (i = 0; i < n; i++) {\n    if (%s & p[i]) {\n%s    }\n  }\n" % (rng.choice(names), inner)
    if rng.random() < .15:
        body += "  /* %s = x; */\n  %s = %s;\n" % (rng.choice(names), rng.choice(names), rng.choice(names))
    src = func(rng, body, name="f")
    return [src, "f" if rng.random() < .96 else "g"]


FUNCTIONS = {"caller_save_slot_drop.variants": variants}
