"""Generators for stack_word_half_read: m2c's `unkspNN` halfword reads out of a stored `spNN` stack word."""
from . import common

WORDS = ["s32", "u32", "M2C_UNK", "int", "s16"]
UNK = ["u16", "s16", "u8", "M2C_UNK16", "s32", "M2C_UNK8", "unsigned int"]


def source(rng):
    out = ["void f(s32 *arg0, s32 a) {"]
    offs = sorted(rng.sample([0x10, 0x14, 0x18, 0x1C, 0x20], rng.randint(1, 3)))
    arrays = {}
    for o in offs:
        if rng.random() < .25:
            arrays[o] = rng.randint(1, 3)
            out.append(f"    s32 sp{o:X}[{arrays[o]}];")
        else:
            out.append(f"    {rng.choice(WORDS[:4] if rng.random() < .93 else WORDS)} sp{o:X};")
    unks = []
    for _ in range(rng.randint(1, 3)):
        o = rng.choice(offs) + rng.choice([0, 1, 2, 2, 3, 4, 6])
        if o not in unks:
            unks.append(o)
            out.append(f"    {rng.choice(UNK)} unksp{o:X};")
    for o in offs:
        if o in arrays:
            if rng.random() < .6:
                out.append(f"    sp{o:X}[0] = a * 8;")
            elif rng.random() < .5:
                out.append(f"    g(&sp{o:X}[1]);")
            elif rng.random() < .5:
                out.append(f"    g(sp{o:X});")
        elif rng.random() < .8:
            out.append(f"    sp{o:X} = a * 8;" if rng.random() < .85 else f"    g(&sp{o:X});")
    for o in unks:
        for _ in range(rng.randint(1, 2)):
            form = rng.random()
            if form < .5:
                out.append(f"    M2C_FIELD(arg0, u16 *, 0x30) = unksp{o:X};")
            elif form < .65:
                out.append(f"    M2C_FIELD(arg0, u8 *, 0x31) = unksp{o:X};")
            elif form < .8:
                out.append(f"    a = a + unksp{o:X};")
            elif form < .9:
                out.append(f"    unksp{o:X} = 1;")
            else:
                out.append(f"    h((s16 *) 0, unksp{o:X});")
    if rng.random() < .3:
        out.append("    " + common.c_text(rng, 3).replace("\n", " "))
    out.append("}")
    return "\n".join(out)


def asm(rng):
    lines = []
    for _ in range(rng.randint(0, 3)):
        o = rng.choice([0x10, 0x12, 0x13, 0x14, 0x16, 0x18, 0x1A, 0x1C, 0x1E, 0x20, 0x22])
        form = rng.random()
        off = f"0x{o:x}" if form < .7 else str(o) if form < .98 else f"0{o}"
        lines.append(f"/* 1 */ {rng.choice(['lhu', 'lh', 'lbu', 'lb', 'lw'])} $v0, {off}($sp)")
    return "\n".join(lines)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["z"]), asm(rng)]


FUNCTIONS = {"stack_word_half_read.variants": variants}
