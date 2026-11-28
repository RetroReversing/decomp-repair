"""Generators for measured_square_loads: m2c `local = M2C_FIELD(..); M2C_FIELD(..) = (s32) (local * local);` pairs and load/nop/mult rows."""
from .wave5_l_common import wrap

NAME = "func_80001234"
DEFINE = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n"


def rows(rng):
    out = []
    for _ in range((rng.randint(2, 4) if rng.random() < .9 else rng.randint(0, 1)) if rng.random() < .95 else 0):
        reg = rng.choice(["$t0", "$v0", "$a1"])
        off = rng.choice(["0x10", "16", "0x20"])
        out.append(("|", "lw %s, %s($a0)" % (reg, off), "lw %s, %s($a0)" % (reg, off)))
        out.append(("|", "", "nop"))
        out.append(("|", "mult %s, %s" % (reg, reg if rng.random() < .9 else "$t1"), "mult %s, %s" % (reg, reg)))
    for _ in range(rng.randint(0, 3)):
        out.insert(rng.randint(0, len(out)), (" ", "addu $v0, $v0, $v1", "addu $v0, $v0, $v1"))
    return out


def source(rng, name):
    n = rng.choice([1, 2, 2, 3, 3, 4, 9])
    locs = ["temp_%s" % c for c in "abcdefghij"[:n]]
    decls = "".join("    s32 %s;\n" % l for l in locs)
    body = ""
    for l in locs:
        base = rng.choice(["arg0", "arg0", "arg1"])
        body += "    %s = M2C_FIELD(%s, s32 *, 0x%x);\n" % (l, base, rng.choice([0x10, 0x14, 0x20]))
        use = l if rng.random() < .95 else "other"
        body += "    M2C_FIELD(%s, s32 *, 0x%x) = (s32) (%s * %s);\n" % (rng.choice(["arg0", "arg2"]), rng.choice([0x30, 0x34]), l, use)
    if rng.random() < .1:
        body += "    return;\n"
    if rng.random() < .05:
        body = "    volatile s32 z;\n" + body
    if rng.random() < .08:
        decls += "    s32 extra;\n"
    return wrap(rng, name, decls + body, "", "void", "void *arg0, void *arg1, void *arg2")


def make(rng):
    header = rng.choice([DEFINE] * 12 + ["", DEFINE + DEFINE, DEFINE + "typedef volatile s32 vs32;\n", "#define M2C_FIELD(a, b, c) 0\n"])
    pre = rng.choice([""] * 12 + [DEFINE])
    src = pre + source(rng, NAME if rng.random() < .96 else "other")
    if rng.random() < .1:
        src = src.replace("temp_a", "arg0", 1)
    return [src, NAME, header, rows(rng)]


FUNCTIONS = {"measured_square_loads.variants": make}
