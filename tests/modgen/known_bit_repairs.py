"""Generators for known_bit_repairs: a 32-bit local initialised from a small range-proven value times a power of two,
then shifted or masked with the matching low-zero mask."""
TYPES32 = ["s32", "u32", "int", "unsigned int", "s32", "u32", "s16"]
NARROW = ["u8", "u16", "unsigned char", "s8"]


def args(rng):
    name = rng.choice(["func_80001000", "f"])
    narrow = rng.choice(NARROW)
    lines = [f"    {narrow} b;", f"    {rng.choice(['u8', 'u16'])} c;"]
    base = rng.choice(["(u8)b"] * 6 + ["(u16)c", "(unsigned short)c", "(s8)b", "(u8)b + 1", "b & 0xf", "(u8)b & 3", "(u16)c >> 2", "7", "b", "(u8)q"])
    chain = []
    lines.append(f"    {rng.choice(TYPES32[:5])} s0 = {base};")
    cur = "s0"
    for k in range(rng.randint(1, 3)):
        v = f"v{k}"
        t = rng.choice(TYPES32)
        factor = rng.choice(["* 4", "* 8", "* 0x10", "<< 2", "<< 3", "<< 1", "* 0x100", "<< 2", "* 4", "* 2", "* 3", "<< 31", ""])
        rhs = f"{cur} {factor}".strip() if factor else cur
        if rng.random() < .1:
            rhs = f"({cur} + 1) {factor}".strip()
        chain.append((v, t, rhs, factor))
        lines.append(f"    {t} {v} = {rhs};")
        cur = v if rng.random() < .6 else "s0"
        if rng.random() < .2:
            lines.append(f"    {v} &= {rng.choice(['0xff', '0x3f', '15', '0xffffffffffU'])};")
    uses = []
    for v, t, rhs, factor in chain:
        z = {"* 4": 2, "<< 2": 2, "* 8": 3, "<< 3": 3, "* 0x10": 4, "* 0x100": 8, "<< 9": 9, "<< 1": 1, "* 2": 1}.get(factor, 0)
        mask = 0xffffffff ^ ((1 << z) - 1)
        mask = mask if rng.random() < .7 else rng.choice([0xfffffffc, 0xfffffff0, 0xffffff00])
        uses.append(rng.choice([f"    x = {v} << {rng.choice(['2', '3', '2', '3', '31', '32', '1'])};", f"    x = {v} & {rng.choice([hex(mask), hex(mask) + 'U', hex(mask), str(mask), '0xff'])};",
                                f"    g({v} << 2);", f"    x = {v} & {hex(mask)};", f"    x = {v} & {hex(mask)};", f"    {v}++;" if rng.random() < .2 else f"    g({v} << 3);"]))
    if rng.random() < .03:
        lines.append("    volatile int w;")
    if rng.random() < .3:
        lines.insert(rng.randint(0, len(lines)), "    if (a) {")
        lines.append("    }")
    src = f"void {name}(int a) {{\n" + "\n".join(lines) + "\n" + "\n".join(uses) + "\n}\n"
    types = "typedef unsigned char u8;\ntypedef unsigned short u16;\ntypedef signed char s8;\ntypedef signed short s16;\ntypedef signed int s32;\ntypedef unsigned int u32;\n"
    if rng.random() < .1:
        types = types.replace("typedef unsigned char u8;", "typedef unsigned short u8;")
    header = types + rng.choice(["", "", "", "#define FOO 1\n", "#define v0 v9\n", "typedef unsigned int myu;\n"])
    arch = rng.choice(["mips"] * 12 + ["x86", "ppc", "arm", None, "sparc"])
    return [src, name if rng.random() < .95 else "g", header, arch]


FUNCTIONS = {"known_bit_repairs.variants": args}
