"""Generators for stack_buffers_one_matrix.variants: m2c frames with equal stack buffers at consecutive offsets."""
TYPES = ["s32", "char", "u8", "s8", "s16", "u16", "u32", "int", "M2C_UNK", "M2C_UNK32", "short"]
SZ = {"s32": 4, "char": 1, "u8": 1, "s8": 1, "s16": 2, "u16": 2, "u32": 4, "int": 4, "M2C_UNK": 4, "M2C_UNK32": 4, "short": 2}


def count(rng, ty, total, spell):
    n = total // SZ[ty]
    if spell == 1 and n:
        return hex(n)
    return str(n)


def variants(rng):
    first = rng.choice([0x10, 0x18, 0x20, 0x8])
    total = rng.choice([0x10, 0x10, 0x10, 0x20, 8, 6])
    k = rng.choice([2, 3, 4, 4])
    decls, offs = [], []
    for j in range(k):
        off = first + j * total
        if rng.random() < .07:
            off += 4
        ty = rng.choice(["s32"] * 3 + TYPES) if rng.random() < .5 else rng.choice(["u8", "char", "s32"])
        if total % SZ[ty]:
            ty = "u8"
        n = count(rng, ty, total if rng.random() > .05 else total * 2, rng.randrange(2))
        sp = ("%X" % off) if rng.random() < .93 else ("%x" % off)
        decls.append(f"    {ty} sp{sp}[{n}];")
        offs.append(off)
    extra = []
    for _ in range(rng.choice([0, 1, 1, 2])):
        off = first + 4 * rng.randrange(0, max(1, k * total // 4 + 1))
        extra.append(f"    {rng.choice(['s32', 'u32', 'int', 'M2C_UNK', 's16'])} sp{off:X};")
    lines = decls + extra
    rng.shuffle(lines)
    uses = []
    for j, off in enumerate(offs):
        uses.append(f"    h(arg0 + 0x{0x18 + 8 * j:X}, sp{off:X});")
    for e in extra:
        nm = e.split()[-1].rstrip(";")
        uses.append(rng.choice([f"    best = {nm};", f"    best += {nm}[1];", f"    {nm} = 3;"]))
    for off in rng.sample(offs, min(2, len(offs))):
        uses.append(rng.choice([f"    best += sp{off:X}[1];", f"    best = *sp{off:X};", f"    best = x.sp{off:X};"]))
    if rng.random() < .6:
        n = rng.choice(["0x10", "0x10", "16", "0x20", "8", "010"])
        kk = rng.choice(["8", "0x8", "6", "0x10", "4", "010"])
        uses.append(f"    best += *(s32 *)((s8 *)sp{offs[0]:X}_rows[0] + i * {n} + {kk});")
        uses.append(f"    best += *(s32 *)((s8 *)sp{offs[0]:X} + i * 0x10 + 8);")
    rng.shuffle(uses)
    body = "\n".join(lines) + "\n    s32 best;\n    s32 i;\n\n" + "\n".join(uses) + "\n"
    if rng.random() < .04:
        body = body.replace("\n", "\n    // note\n", 1)
    if rng.random() < .03:
        body = "#if 1\n" + body
    return [f"void f(s32 arg0) {{\n{body}}}\n", "f"]


FUNCTIONS = {"stack_buffers_one_matrix.variants": variants}
