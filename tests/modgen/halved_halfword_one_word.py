"""Generators for halved_halfword_one_word (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def bit(x, rng):
    return rng.choice(["(u32) ({x} << 0x10) >> 0x1F", "(u32)({x}<<16)>>31", "(unsigned int) ( {x} << 0x10 ) >> 31", "(u32) ({x} << 8) >> 0x1F"]).format(x=x)


def halve(d, x, bias, rng):
    a = f"(s16) {x} + {bias}"
    if rng.random() < .3:
        a = f"{bias} + (s16) {x}"
    return rng.choice([f"{d} = (u16) ((s32) ({a}) >> 1);", f"{d} = (unsigned short) ( (s32) ( {a} ) >> 1 );"])


def variants(rng):
    x = rng.choice(["x", "arg0", "h"])
    t = rng.choice(["t2", "sign"])
    d = rng.choice(["t", "out", x])
    lines = []
    decls = [f"s32 {t};"] if rng.random() < .92 else []
    if rng.random() < .1:
        decls.append(f"s32 {t};")
    for i in range(rng.randint(1, 3)):
        kind = rng.choice(["split", "split", "inline", "copy", "copy2"])
        dd = d if i == 0 else rng.choice(["t", "u", "w2"])
        if kind in ("split", "copy", "copy2"):
            tt = t if i == 0 else rng.choice([t, "t3"])
            xx = x if rng.random() > .08 else "other"
            tb = tt if rng.random() > .08 else "t9"
            lines.append(f"{tt} = {bit(x, rng)};\n    " + halve(dd, xx, tb, rng))
            if kind == "copy":
                lines.append(f"v = {dd};")
            if kind == "copy2":
                lines.append(f"{x} = {dd};")
            if tt != t:
                decls.append(f"s32 {tt};")
        else:
            xx = x if rng.random() > .08 else "other"
            lines.append(halve(dd, xx, "(" + bit(x, rng) + ")", rng))
            if rng.random() < .3:
                lines.append(f"v = {dd};")
    if rng.random() < .3:
        lines.append(rng.choice(["y = u;", "w2 = t;", "g(t);", "k = t + 1;", "t = 1;"]))
    if rng.random() < .1:
        lines.append(common.c_text(rng, 4))
    body = "\n    ".join(decls + [rng.choice(["s32 v;", "s32 t;", ""])] + lines)
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, body), name]


FUNCTIONS = {"halved_halfword_one_word.variants": variants}
