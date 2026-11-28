"""Generators for symbol_low_half_offset (tests/module_diff.py)."""

NAMES = ["f", "func_80075D54", "toggle"]

ADDRS = [
    ("80075D54", ["0x5D54", "23892", "0x5D50", "0"]),
    ("8007D554", ["0xD554", "-0x2AAC", "- 0x2AAC", "-10924", "0xD550"]),
    ("80010080", ["0x80", "128", "0x0080", "0x84"]),
]


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    lines = []
    syms_used = []
    for _ in range(rng.randint(1, 8)):
        addr, offs = rng.choice(ADDRS)
        sym = f"D_{addr}"
        syms_used.append((sym, offs))
        k = rng.choice(offs)
        if rng.random() < 0.025:
            k = rng.choice(["010", "-010", "\u0660\u0661", "-\u0660\u0661", "\u0660\u0660"])
        if rng.random() < 0.55:
            lines.append(f"    M2C_FIELD(&{sym}, s32 *, {k}) = 1;")
        else:
            cast_t = rng.choice(["s8", "u8", "char"])
            lines.append(f"    *(s32 *)(({cast_t} *)&{sym} + {k}) = 1;")
    if rng.random() < 0.1:
        lines.append("    M2C_FIELD(&gState, s32 *, 0x10) = 2;")
    src = f"void {fn}(void) {{\n" + "\n".join(lines) + "\n}\n"

    mode = rng.random()
    if mode < 0.2:
        return [src, name]
    if mode < 0.3:
        return [src, name, None]
    if mode < 0.4:
        return [src, name, ""]
    asm_lines = []
    for sym, offs in syms_used[:3]:
        if rng.random() < 0.85:
            asm_lines.append(f"    lui $v1, %hi({sym})")
        off = rng.choice(offs)
        if rng.random() < 0.03:
            off = rng.choice(["08", "\u0660\u0661", "\u0660\u0660"])
        op = rng.choice(["sw", "lw", "lbu", "sh", "swc1", "ldc1"])
        if rng.random() < 0.15:
            asm_lines.append(f"    {op} $a0, %lo({sym})($v1)")
        else:
            asm_lines.append(f"    {op} $a0, {off}($v1)")
    return [src, name, "\n".join(asm_lines) + "\n"]


FUNCTIONS = {"symbol_low_half_offset.variants": args}
