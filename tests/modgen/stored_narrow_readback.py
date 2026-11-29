"""Generators for stored_narrow_readback: m2c's `(x << 0x11) >> 0x12` after a halfword store of `x * 2`, with and without the `temp` locals."""
import random


def fn(rng, name):
    k = rng.choice([1, 1, 2, 3])
    mul = rng.choice([f"x * {1 << k}", f"x << {k}", f"x * {1 << k}", f"x * {1 << k}", f"x << {k}", "x * 3" if rng.random() < .3 else "x * 2"])
    place = rng.choice(["D_80001000", "M2C_FIELD(&D_80001000, s16 *, 4)", "D_80001000", "M2C_FIELD(&D_80003000, u16 *, 0x6)", "D_80003000", "p->v" if rng.random() < .2 else "D_80001000"])
    n = rng.choice([1, 2, 2, 3, 1, 15])
    hold = rng.random() < .55
    prod = f"    temp_v0 = {mul};\n    {place} = temp_v0;\n" if hold else f"    {place} = {mul};\n"
    between = rng.choice(["", "", "", "", "    D_80004000 = 5;\n", "    sp10 = 3;\n", f"    {rng.choice(['x', 'D_80001000', 'temp_v0'])} = 1;\n" if rng.random() < .3 else "", "    func_80001000();\n" if rng.random() < .3 else "", "    if (x) {\n" if rng.random() < .2 else ""])
    up = 16 + k if rng.random() < .85 else rng.choice([16, 20, 0x11, 9])
    up = rng.choice([hex(up), str(up)])
    down = rng.choice([16 + n, 16 + n, 16 + n, 0x12, 16 + n, 31 if rng.random() < .2 else 17])
    down = rng.choice([hex(down), str(down)])
    cast = rng.choice(["(s32) ", "(s32) ", "", "(int) "])
    read = f"{cast}(x << {up}) >> {down}"
    if rng.random() < .03:
        read = read.replace("0x", "0")
    if rng.random() < .55:
        use = f"    temp_a0 = {read};\n    D_80005000 = (s16) temp_a0;\n    D_80006000 = (s16) temp_a0;\n"
        decl = "    s32 temp_a0;\n"
    else:
        use = f"    D_80005000 = {read};\n    D_80006000 = {read};\n"
        decl = ""
    decl += "    s32 temp_v0;\n" if hold else ""
    if rng.random() < .1:
        decl += "    s32 temp_v1;\n"
    return (f"extern s16 D_80001000;\nextern u16 D_80003000;\nvoid {name}(s32 x, s32 y) {{\n{decl}{prod}{between}{use}}}\n")


def args(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    return [fn(rng, name), name if rng.random() < .95 else "h"]


FUNCTIONS = {"stored_narrow_readback.variants": args}
