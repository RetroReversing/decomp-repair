"""Generators for field_extract_scale_split (tests/module_diff.py)."""
from .wave3_m_common import func

VALS = ["index", "idx", "glyph", "(u16) index", "(unsigned short) g", "(u32)v", "(unsigned) w", "arg0"]
NAMES = ["col", "row", "x", "y", "index", "t"]
SHIFTS = ["4", "4", "3", "8", "0x4", "4u", "16"]
OPS = ["*", "*", "<<"]
SCALES = ["8", "8", "16", "2", "0x8", "8u", "3"]


def mask(rng, shift):
    n = int(shift.rstrip("uU"), 0)
    m = (1 << n) - 1
    if rng.random() < .15:
        return rng.choice(["0xF", "15", "7", "0xff", "010"])
    return rng.choice([hex(m).upper().replace("0X", "0x"), str(m), hex(m) + "u"])


def variants(rng):
    lines = []
    decls = []
    for _ in range(rng.randint(1, 3)):
        v = rng.choice(VALS)
        sh = rng.choice(SHIFTS)
        a, b = rng.sample(NAMES, 2)
        if rng.random() < .05:
            b = a
        va = v if rng.random() < .85 else rng.choice(VALS)
        op1, op2 = rng.choice(OPS), rng.choice(OPS)
        sc = rng.choice(SCALES)
        low = "%s = (%s & %s) %s %s;" % (a, v, mask(rng, sh), op1, sc)
        high = "%s = (%s >> %s) %s %s;" % (b, va, sh, op2, rng.choice(SCALES))
        pair = [low, high] if rng.random() < .5 else [high, low]
        lines.append("    " + "\n    ".join(pair))
        if rng.random() < .2:
            lines.append("    foo();")
        if rng.random() < .1:
            lines.append("    x = 1;")
    for n in NAMES:
        if rng.random() < .75:
            decls.append("    %s %s;" % (rng.choice(["s32", "u16", "int", "unsigned short", "u8", "s16", "long", "unsigned int"]), n))
    body = "\n".join(decls) + "\n" + "\n".join(lines)
    return [func(rng, body), "func_80001234" if rng.random() < .95 else "nothere"]


FUNCTIONS = {"field_extract_scale_split.variants": variants}
