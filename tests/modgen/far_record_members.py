"""Generators for far_record_members (tests/module_diff.py): asm reading far symbols through base + built constant."""

KINDS = {1: ["u8", "s8", "char"], 2: ["u16", "s16", "short"], 4: ["s32", "u32", "f32", "int", "float", "unsigned"]}
OPS = {1: ["lb", "lbu", "sb"], 2: ["lh", "lhu", "sh"], 4: ["lw", "sw", "lwc1", "swc1"]}


def number_text(rng, value):
    k = rng.random()
    if k < .35:
        return hex(value)
    if k < .5:
        return str(value)
    if k < .7 and value % 0x10000 == 0:
        return f"({hex(value)} >> 16)"
    return f"({hex(value)} & 0xFFFF)"


def args(rng):
    base_addr = rng.choice([0x80100000, 0x80200000, 0x801A0000])
    base = f"D_{base_addr:08X}" if rng.random() < .93 else f"D_{base_addr:07X}"
    far = rng.choice([0x8000, 0x9000, 0x12000, 0x48000, 0x4000])
    lines = []
    if rng.random() < .1:
        lines.append(f"glabel {base}_f")
    lines.append(f"/* 0 1 */ lui $t0, %hi({base})")
    lines.append(f"/* 4 */ addiu $t0, $t0, %lo({base})")
    hi = far & ~0xFFFF
    lo = far & 0xFFFF
    use_reg = "$t0"
    if rng.random() < .85:
        lines.append(f"lui $t1, {number_text(rng, hi >> 16 << 16) if hi else '0'}" if rng.random() < .3 else f"lui $t1, {hex(hi >> 16)}")
        if lo:
            lines.append(f"ori $t1, $t1, {number_text(rng, lo)}")
        lines.append("addu $t2, $t0, $t1" if rng.random() < .85 else "addu $t2, $t1, $t0")
        use_reg = "$t2"
    members = {}
    for _ in range(rng.randint(1, 5)):
        width = rng.choice([4, 4, 2, 1])
        offset = rng.choice([0, 4, 8, 0xC, 0x10, 2, 1, -4, 0x7FFF, 0x8000, 0xFFFC])
        op = rng.choice(OPS[width])
        reg = use_reg if rng.random() < .9 else "$t3"
        if rng.random() < .1:
            lines.append("jal func")
            lines.append("nop")
        off_text = hex(offset) if rng.random() < .8 else number_text(rng, offset & 0xFFFF)
        lines.append(f"{op} $v0, {off_text}({reg})")
        s = offset - 0x10000 if 0x8000 <= offset <= 0xFFFF else offset
        members[far + s if use_reg == "$t2" else s] = width
    if rng.random() < .1:
        lines.append("lab:")
    asm = "\n".join(lines) + rng.choice(["", "\n", "\r\n"])
    src = ""
    for off, width in members.items():
        if off > 0 and rng.random() < .93:
            if rng.random() < .1:
                width = rng.choice([1, 2, 4])
            src += f"extern {rng.choice(KINDS[width])} D_{base_addr + off:08X};\n"
    if rng.random() < .7:
        src += f"extern u8 {base}[];\n" if rng.random() < .5 else f"extern s32 {base};\n"
    use = "".join(f"  x = D_{base_addr + off:08X};\n" for off in members if off > 0)
    if rng.random() < .08:
        use += f"  y = {base};\n"
    if rng.random() < .05:
        src += f"typedef int Far_{base};\n"
    if rng.random() < .04:
        use += "  asm(\"nop\");\n"
    src += "void handler(void)\n{\n  s32 x, y;\n" + use + "}\n"
    return [src, rng.choice(["handler"] * 20 + ["nope"]), asm if rng.random() < .97 else ""]


FUNCTIONS = {"far_record_members.variants": args}
