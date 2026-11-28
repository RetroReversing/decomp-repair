"""Generators for global_offset_symbol (tests/module_diff.py): reads of `(*(T *)((s8 *)&D_x + K))` and M2C_FIELD spellings."""
NAME = "run"

BASES = [0x800B84B8, 0x800B84B8, 0x80100000, 0x800B8000, 0xFFFFFFF0]
TYPES = ["s16", "u16", "s32", "u8", "unsigned char", "int", "short", "float", "unsigned  short", "long"]
KS = ["2", "4", "-2", "(2)", "( 4 )", "0x10", "-0x8", "0", "0x2000", "-8"]


def site(rng, base):
    t, k = rng.choice(TYPES), rng.choice(KS) if rng.random() < .985 else "010"
    b = f"D_{base:08X}"
    amp = rng.choice(["&", "&", "& ", ""])
    if rng.random() < .75:
        cast = rng.choice(["s8", "u8", "char", "s8", "s16"])
        return f"(*({t} *)(({cast} *){amp}{b} + {k}))"
    return f"M2C_FIELD({amp}{b}, {t} *, {k})"


def variants(rng):
    base = rng.choice(BASES)
    sites = [site(rng, base) for _ in range(rng.randint(1, 4))]
    if rng.random() < .5:  # make the sites agree on type so groups form
        t = rng.choice(["s16", "u16", "s32"])
        sites = [s.replace("s16", t) if rng.random() < .8 else s for s in sites]
    body = "".join(f"  x = {s};\n" for s in sites)
    if rng.random() < .3:
        body += f"  {sites[0]} = 3;\n"
    ty = rng.choice(["s16", "u16", "s32", "s8", "float"])
    other = rng.choice(["", f"extern {ty} D_{base:08X};\n", f"extern s32 D_{base:08X}[4];\n", f"extern {ty} D_{base + 2:08X};\n",
                        f"extern s16 D_{base + 2:08X};\n", f"extern s16 D_{base + 2:08X}[2];\n", f"extern s16 D_{base + 4:08X};\n", f"extern s16 D_{base - 2:08X};\n"])
    head = rng.choice(["", "", "extern s16 D_%08X;" % (base + 2), "/* extern s16 D_%08X; */ extern s32 D_%08X;" % (base + 2, base), "extern s32 D_%08X;" % base, "// c\nextern u16 D_%08X;" % (base + 4)])
    if rng.random() < .15:
        other, head = other.replace("D_", "D_", 1), head
    src = f"{other}void {NAME}(void)\n{{\n  s32 x;\n{body}}}\n"
    if rng.random() < .1:
        src = src.replace(f"void {NAME}", f"void {NAME}", 1).replace("void ", "static void ", 1)
    if rng.random() < .05:
        src = "#define Q 1\n" + src
    return [src, NAME, head]


FUNCTIONS = {"global_offset_symbol.variants": variants}
