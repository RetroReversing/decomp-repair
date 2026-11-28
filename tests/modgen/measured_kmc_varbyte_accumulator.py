"""Generators for measured_kmc_varbyte_accumulator (tests/module_diff.py): a variable-byte decoder and its diff rows."""
from .wave5_l_common import ASM_NOISE, wrap, noise

NAME = "func_80001234"


def rows(rng, need=True):
    need_changed = [("addu $a0, $a0, $v0", "or $a0, $a0, $v0"), ("move $v0, $a0", "andi $v0, $a0, 255")]
    left = ["sll $a0, $a0, 7", "andi $v0, $v1, 127"]
    out = []
    for _ in range(rng.randint(15, 35) if rng.random() < .95 else rng.choice([5, 14, 36, 40])):
        out.append((rng.choice([" ", " ", "|", "<", ">"]), rng.choice(ASM_NOISE), rng.choice(ASM_NOISE)))
    if rng.random() < .93:
        for l, r in need_changed:
            if rng.random() < .96:
                out.insert(rng.randint(0, len(out)), (rng.choice(["|", "<", ">"]), rng.choice(["", "  "]) + l.replace(", ", rng.choice([", ", ",  "])), r))
    for l in left:
        if rng.random() < .93:
            out.insert(rng.randint(0, len(out)), (rng.choice([" ", "|"]), l, rng.choice(["", "x"])))
    if rng.random() < .1:
        out.insert(0, ("|", "addu $a0, $a0, $v0", "or $a0, $a0, 0x7f"))
    return out


def make(rng):
    acc = rng.choice(["acc", "v", "x"])
    byte = rng.choice(["b", "byte", "c"])
    upd = rng.choice(["%s = (%s << 7) + (%s & 0x7F);", "%s = ( %s <<7 ) + ( %s & 0x7f ) ;", "%s = (%s << 7) + (%s & 0x7E);", "%s = (%s << 6) + (%s & 0x7F);"]) % (acc, acc, byte)
    body = ["    u8 %s;" % acc, "    u8 %s;" % byte] if rng.random() < .93 else ["    u8 %s;" % acc]
    body += ["    %s = 0;" % acc, "    %s = *arg0++;" % byte, "    " + upd]
    if rng.random() < .1:
        body.append("    " + upd)
    if rng.random() < .1:
        body.append("    foo(&%s);" % acc)
    body += noise(rng, rng.randint(0, 2))
    body.append("    return %s;" % acc if rng.random() < .94 else "    return 0;")
    ret = "u8" if rng.random() < .93 else "s32"
    pre = rng.choice(["", "", "", "u8 %s(u8 *p);\n" % NAME, "volatile u8 z;\n"])
    src = wrap(rng, NAME, "\n".join(body), pre, ret, "u8 *arg0")
    return [src, NAME, rng.choice(["", "", "u8 %s(u8 *p);" % NAME]), rows(rng)]


FUNCTIONS = {"measured_kmc_varbyte_accumulator.variants": make}
