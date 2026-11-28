"""Generators for symbol_high_half_read (tests/module_diff.py)."""
from . import common

TYPES = ["u32", "s32", "int", "unsigned int", "long", "unsigned long", "u16", "unsigned char", "float", "s16"]
SYMS = ["D_80001000", "G", "gFlag", "x_1", "sym"]


def read(rng, sym):
    kind = rng.choice(["u16", "s16", "u8"])
    if rng.random() < .5:
        return f"*(({kind} *) ((&{sym})))" if False else f"*(({kind} *) (&{sym}))"
    return f"*(({kind} *) (((char *) (&{sym})) + 0))"


def source(rng):
    lines = []
    for _ in range(rng.randint(1, 4)):
        lines.append(f"extern {rng.choice(TYPES[:6] if rng.random() < .9 else TYPES)} {rng.choice(SYMS)};")
    for _ in range(rng.randint(1, 5)):
        lines.append(rng.choice(["x = {r};", "y = {r} + 1;", "if ({r}) {{ z = 1; }}", "foo({r}, {r});", "{r};", "{r};", "{c}"]).format(
            r=read(rng, rng.choice(SYMS)), c=common.c_text(rng, 3)))
    return rng.choice(["\n", "\n  "]).join(lines)


def variants(rng):
    s = source(rng)
    header = rng.choice([None, "", source(rng) if rng.random() < .6 else "extern u32 G;\nextern int D_80001000;"])
    return [s, rng.choice([None, "fn"]), header, rng.choice([None, None, "mips", "mips", "mips", "mips", "arm", "ppc"])]


FUNCTIONS = {"symbol_high_half_read.variants": variants}
