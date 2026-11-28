"""Generators for spill_array_scalars: split local spNN[K] arrays into scalars."""
from . import common

NAMES = ["func_80001234", "sampler", "f"]
TYPES = ["s32", "u32", "M2C_UNK", "int"]


def source(rng, name):
    lines = [f"void {name}(s32 *arg0, s32 a) {{"]
    if rng.random() < 0.1:
        lines.append("    s32 sp10_0;")
    if rng.random() < 0.08:
        lines.append(rng.choice(["    asm(\"nop\");", "    __asm__(\"nop\");", "    volatile s32 v;"]))
    offs = rng.sample([0x10, 0x18, 0x20, 0x30], rng.randint(1, 3))
    for o in offs:
        ty = rng.choice(TYPES)
        sz_pick = rng.random()
        if sz_pick < 0.65:
            sz = rng.choice(["2", "3", "4", "0x3", "0X2", "٢"])
            sz_val = int(sz, 0)
        elif sz_pick < 0.78:
            sz = rng.choice(["0", "1", "129", "0x81", "٠٠٠"])
            sz_val = int(sz, 0)
        elif sz_pick < 0.90:
            sz = rng.choice(["010", "٠١٠"])  # octal / leading-zero ValueError in Python!
            sz_val = 8
        else:
            sz = "0x" + "1" + "0" * 35  # >128-bit hex
            sz_val = 200
        lines.append(f"    {ty} sp{o:X}[{sz}];")
        if rng.random() < 0.35:
            lines.append(f"    u8 unksp{o + 3:X};")
            lines.append(f"    M2C_FIELD(arg0, u8 *, 0x10) = unksp{o + 3:X};")
        for u in range(rng.randint(0, 3)):
            r = rng.random()
            if r < 0.55:
                idx = rng.choice([str(u % max(sz_val, 1)), f"0x{u % max(sz_val, 1):x}"])
                lines.append(f"    sp{o:X}[{idx}] = a;")
                lines.append(f"    a += sp{o:X}[{idx}];")
            elif r < 0.70:
                lines.append(f"    a += sp{o:X}[{sz_val}];")  # out of bounds
            elif r < 0.80:
                lines.append(f"    g(&sp{o:X}[0]);")
            elif r < 0.88:
                lines.append(f"    g(sp{o:X});")
            elif r < 0.94:
                lines.append(f"    sp{o:X}[a] = 1;")
            elif r < 0.97:
                bad_idx = rng.choice(["010", "٠١٠"])
                lines.append(f"    a += sp{o:X}[{bad_idx}];")  # octal / leading-zero index ValueError
            else:
                big_idx = rng.choice(["0x1" + "0" * 35, "9" * 4305])
                lines.append(f"    a += sp{o:X}[{big_idx}];")
        if rng.random() < 0.15:
            lines.append(f"    if (a && sp{o:X}[0]) return;")
    if rng.random() < 0.15:
        lines.append("    " + common.c_text(rng, 3).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def asm(rng):
    if rng.random() < 0.08:
        return "lhu $t0, ١٨($sp)"
    lines = []
    for _ in range(rng.randint(0, 2)):
        off = rng.choice(["0x13", "0x1b", "0x23", "010", "٠١٠"])
        lines.append(f"{rng.choice(['lbu', 'lb', 'lhu', 'lh'])} $v0, {off}($sp)")
    return "\n".join(lines)


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    a = [source(rng, fn), name]
    if rng.random() < 0.65:
        a.append(rng.choice([asm(rng), "", None]))
    return a


FUNCTIONS = {"spill_array_scalars.variants": args}
