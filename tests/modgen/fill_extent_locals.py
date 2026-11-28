"""Generators for fill_extent_locals (tests/module_diff.py): m2c frames with a filled `u8 spXX[n]` array, scalar locals inside the fill's span
and `local = D_8xxxxxxx;` reads after the fill."""

FILLS = ["memSet", "bzero", "func_memset", "Memset", "memset"]
SCALARS = ["s32 sp{o}", "s32 *sp{o}", "u8 sp{o}", "s16 sp{o}", "f32 sp{o}", "void *sp{o}", "u8 **sp{o}", "weird sp{o}", "s64 sp{o}", "M2C_UNK sp{o}", "char sp{o}"]


def args(rng):
    base = rng.choice([0x10, 0x20, 0x18])
    count = rng.choice([0x8C, 0x10, 0x20, "010", "12"])
    cnt = f"0x{count:X}" if isinstance(count, int) else count
    length = rng.choice(["0x98", "0x98", "0x30", "152", "0x98U", "0x2000", "0x10", "010", "0x40L"])
    lines = [f"    u8 sp{base:X}[{cnt}];"]
    used = []
    for _ in range(rng.randint(0, 4)):
        off = base + rng.choice([0x4, 0x8, 0x80, 0x88, 0x8C, 0x94, 0x98, 0x9C, 0x30, 0x50, 0x0C])
        d = rng.choice(SCALARS).format(o=f"{off:X}")
        lines.append(f"    {d};")
        used.append(f"sp{off:X}")
    if rng.random() < .15:
        lines.append(f"    u8 sp{base + rng.choice([0x20, 0x40]):X}[0x10];")
    lines.append("    s32 base;")
    lines.append("    s32 other[4];")
    callee = rng.choice(FILLS)
    dest = rng.choice([f"sp{base:X}", f"&sp{base:X}", "other", "nope"])
    mid = rng.choice([f"{callee}({dest}, 0, {length});", f"{callee}({dest}, {length});", f"{callee}({dest}, -1, {length});", f"x.{callee}({dest}, 0, {length});"])
    body = [f"    {mid}"]
    read = rng.choice(["    base = D_800F90E0;", "    base = D_800F90E0[1];", "    sp10 = D_800F90E0;", "    base = D_800F90E0; x = 1;", "    other = D_800F90E0;", "    base = D_800F90;"])
    if rng.random() < .8:
        body.append(read)
    for u in used:
        body.append(rng.choice([f"    {u} = 1;", f"    foo(&{u});", f"    x = {u} + 1;", f"    y{u} = 2;"]))
    if rng.random() < .3:
        body.insert(0, rng.choice(["    x = 1;", "    if (a) {"]))
        if body[0].endswith("{"):
            body.append("    }")
    if rng.random() < .1:
        body.append('    __asm__("nop");')
    rng.shuffle(lines[1:]) if False else None
    src = "void f(void) {\n" + "\n".join(lines) + "\n" + "\n".join(body) + "\n}\n"
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"fill_extent_locals.variants": args}
