"""Generators for indexed_store_width: m2c word stores of small constants into scaled tables, with the target's stores."""
NAMES = ["f", "func_80001234"]


def asm(rng):
    rows = []
    for _ in range(rng.randint(1, 4)):
        op = rng.choice(["sh", "sh", "sw", "SW", "sb"])
        base = rng.choice(["v0", "sp", "a1", "fp", "t0"])
        off = rng.choice(["", "0x10(", "-4(", "%lo(D_800BE210)(", "8("])
        rows.append("%s $v1, %s$%s)" % (op, off if off.endswith("(") else "(", base) if off in ("", ) else "%s $v1, %s$%s)" % (op, off, base))
    return "\n".join(rows) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    lines = []
    for _ in range(rng.choice([1, 1, 2, 3, 4])):
        ty = rng.choice(["s32", "u32", "int", "unsigned int", "long", "s16", "u8"])
        idx = rng.choice(["idx * 2", "(idx << 1)", "2 * idx", "idx * 4", "idx", "idx << 2"])
        val = rng.choice(["0x19", "25", "0x8000", "0xFFFF", "0x10000", "0", "010", "0xFFFFFFFF"] if rng.random() < .1 else ["0x19", "25", "0x8000", "0xFFFF", "0x10000", "0", "0x7FFF"])
        form = rng.choice(["*(%s *)(%s + D_800BE210) = %s;", "*((%s *)(%s + D_800BE210)) = %s;", "*(%s *) (%s + D_800BE210) = %s ;", "*(%s*)D_800BE210 = %s;"])
        if form.count("%s") == 2:
            lines.append("    " + form % (ty, val))
        else:
            lines.append("    " + form % (ty, idx, val))
    src = "void %s(int idx) {\n%s\n}\n" % (name, "\n".join(lines))
    a = asm(rng) if rng.random() > .05 else ""
    return [src, name if rng.random() < .96 else "zz", a]


FUNCTIONS = {"indexed_store_width.variants": args}
