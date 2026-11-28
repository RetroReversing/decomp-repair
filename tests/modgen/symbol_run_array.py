"""Generators for symbol_run_array (tests/module_diff.py): a memset of an address-named symbol and uses of words inside it."""
import random

from . import common

TYPES = ["s32", "u32", "int", "unsigned int", "vs32", "volatile s32", "u16", "unsigned long"]
CASTS = ["s32", "u32", "int", "unsigned"]


def source(rng):
    base = rng.randrange(0x80112000, 0x80112F00, 4)
    size = rng.choice([0x24, 0x10, 0x40, 0x18, 0x30, 0x24, 0x24, 0x24, 4, 8])
    suffix = rng.choice([""] * 12 + ["u", "L"])
    syms = [base] + [base + (rng.randrange(0, size, 4) if rng.random() < .8 else rng.randrange(-8, size + 8, 4)) for _ in range(rng.randint(1, 6))]
    decl = []
    for a in dict.fromkeys(syms):
        if rng.random() < .95:
            decl.append(f"extern {rng.choice(TYPES[:5] * 3 + TYPES)} D_{a:08X};")
    out = decl + ["", "void f(s32 a) {"]
    form = rng.choice(["memset(&D_{b:08X}, 0, {s});"] * 6 + ["memset(D_{b:08X}, 0, {s});", "memset((void *)&D_{b:08X}, 0, {s});", "memset(&D_{b:08X}, 1, {s});"])
    out.append("    " + form.format(b=base, s=hex(size) + suffix if rng.random() < .6 else str(size) + suffix))
    for _ in range(rng.randint(1, 6)):
        a = rng.choice(syms)
        r = rng.random()
        if r < .45:
            out.append(f"    D_{a:08X} = {rng.randint(0, 3)};")
        elif r < .8:
            delta = rng.randrange(0, 0x20, 4)
            sign, off = ("-", delta) if rng.random() < .5 else ("+", delta)
            tail = f" {sign} {hex(off)}{rng.choice(['', '', 'u'])}" if rng.random() < .85 else ""
            ch = rng.choice(["char", "u8", "s8", "unsigned char"])
            out.append(f"    *({rng.choice(CASTS)} *)(({ch} *)&D_{a:08X}{tail}) = 1;")
        elif r < .9:
            out.append(f"    a = D_{a:08X}[2];" if rng.random() < .5 else f"    a = &D_{a:08X} != 0;")
        else:
            out.append(common.c_text(rng, 4))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"symbol_run_array.variants": variants}
