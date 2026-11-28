"""Generators for field_extract_signed_cast (tests/module_diff.py)."""
from .wave3_m_common import func

XS = ["word", "obj->flags", "(u32) w", "*p", "g[i]", "f(x)", "a.b", "x++", "y = z", "(s32) q", "a == b", "((u32) a)", "x[(i + 1)]", "w >> 2"]
MASKS = ["0xF", "15", "0xFFFF", "0x10000", "0x7", "0xff", "1", "0", "0xf", "0x7", "00"] + ["0x1f", "0xF"] * 3
MASKS_RARE = ["010"]
NS = ["12", "0x10", "4", "0", "31", "8"]
CTX = ["{e} < n", "n < {e}", "{e} <= n", "n >= {e}", "{e} > i", "k = {e};", "n <<{e}", "{e} == n", "x > {e}", "(s32) {e} < n",
       "{e} >> 1", "{e}<n", "n>{e}", "n<={e}", "a << {e} < b", "{e} >= 3"]


def variants(rng):
    lines = []
    for _ in range(rng.randint(0, 4)):
        e = "((%s >> %s) & %s)" % (rng.choice(XS), rng.choice(NS), rng.choice(MASKS_RARE if rng.random() < .02 else MASKS))
        if rng.random() < .1:
            e = e.replace("((", "( (", 1)
        lines.append("    if (" + rng.choice(CTX).format(e=e).rstrip(";") + ") {\n        foo();\n    }")
    src = func(rng, "\n".join(lines))
    return [src, "func_80001234" if rng.random() < .95 else "nothere"]


FUNCTIONS = {"field_extract_signed_cast.variants": variants}
