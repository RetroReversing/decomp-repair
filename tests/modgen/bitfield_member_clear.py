"""Generators for bitfield_member_clear (tests/module_diff.py): `(*(s32 *)(ADDR)) &= K;` and the staged `{ s32 andMask = K; ... }`
with K a clear of one run of bits spelled in the usual ways, and the spoilers (halfword runs, bit 31, non-contiguous, ++)."""
from . import common

ADDRS = ["((char *)(p) + 0x58)", "(p + 0x10)", "((u8 *)q + 8)", "(a)", "(b + c * 4)", "(x++)"]
TYPES = ["s32", "u32", "int", "unsigned int", "unsigned"]


def mask(rng):
    a = rng.randint(0, 30)
    b = rng.randint(a, min(30, a + rng.choice([2, 5, 9, 13])))
    run = ((1 << (b - a + 1)) - 1) << a
    if rng.random() < .1:
        run |= 1 << rng.randint(0, 31)  # not one run
    inv = (~run) & 0xFFFFFFFF
    return rng.choice([f"-0x{run + 1:X}" if run < 0x80000000 else f"0x{inv:X}", f"~0x{run:X}", f"0x{inv:X}", f"0x{inv:x}U", f"~{run}",
                       f"- {run + 1}", f"-{run + 1}", f"{inv}", f"~ 0x{run:X}UL", "-007" if rng.random() < .03 else "-0x1C1", "0xFFFF"])


def lhs(rng):
    return f"(*({rng.choice(TYPES)} *){rng.choice(ADDRS)})"


def variants(rng):
    lines = []
    for _ in range(rng.randint(1, 6)):
        l = lhs(rng)
        k = mask(rng)
        if rng.random() < .55:
            lines.append(f"    {l} &= {k};")
        else:
            lines.append(f"    {{\n        s32 andMask = {k};\n        andMask &= {l};\n        {l} = andMask;\n    }}")
        if rng.random() < .3:
            lines.append("    " + rng.choice(["x = 1;", "g(p);", "MaskField1 y;", f"{l} |= 4;"]))
    src = "void func_80001000(int *p) {\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["func_80001000"] * 12 + ["missing"]), ""]


FUNCTIONS = {"bitfield_member_clear.variants": variants}
