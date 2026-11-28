"""Generators for target_byte_index_scale: m2c's doubled index scale over a halfword base, and the target's bounds-checked word load."""
NAMES = ["f", "func_80001234"]


def asm(rng, field, off):
    rows = ["lw $v0, %s($s0)" % field, "lh $v1, %s($v0)" % rng.choice(["0", "0x0"]), "slt $t0, $a1, $v1", "beqz $t0, .L80001000",
            "sll $t1, $a1, %s" % rng.choice(["2", "0x2"]), "addu $t1, $t1, $v0", "lw $t2, %s($t1)" % off]
    p = rng.random()
    if p < .12:
        rows[rng.randrange(1, 4)] = "nop"
    elif p < .2:
        rows[5] = "addu $t1, $t1, $a2"
    elif p < .27:
        rows[2] = "slt $t0, $a2, $v1"
    elif p < .32:
        rows[6] = rows[6].replace("$t1", "$t2")
    elif p < .36:
        rows[4] = rows[4].replace("2", "3")
    elif p < .4:
        rows.insert(3, "nop")
    elif p < .43:
        rows[0] = rows[0].replace("lw", "LW")
    elif p < .46:
        rows[1] = rows[1].replace("lh", "LH")
    elif p < .48:
        rows[0] = "lw $v0, 010($s0)"
    out = []
    for r in rows:
        out.append(rng.choice(["", "  "]) + (rng.choice(["/* 1 2 3 */ ", ""])) + r)
    return rng.choice(["\n", "\r\n"]).join(out) + rng.choice(["\n", ""])


def args(rng):
    name = rng.choice(NAMES)
    field = rng.choice(["0x14", "20", "0x18"])
    off = rng.choice(["0xc", "12", "0x10"])
    parts = []
    for _ in range(rng.choice([1, 1, 2])):
        f = rng.choice([field, field, rng.choice(["0x14", "0x18", "0x1C"])])
        o = rng.choice([off, off, rng.choice(["0xC", "0x10", "8"])])
        scale = rng.choice(["4", "0x4", "2"])
        ty = rng.choice(["s16 * *", "s16 **", "s16 *", "u16 **"])
        parts.append("    x += M2C_FIELD(((idx * %s) + M2C_FIELD(rec, %s, %s)), s32 *, %s);" % (scale, ty, f, o))
    src = "void %s(void *rec, int idx) {\n%s\n}\n" % (name, "\n".join(parts))
    return [src, name if rng.random() < .96 else "zz", asm(rng, field, off) if rng.random() > .05 else ""]


FUNCTIONS = {"target_byte_index_scale.variants": args}
