"""Generators for measured_byte_clamp: the clamp tail `ret = 0; if (v >= N) { ... ret = out & 0xFF; } return ret;` plus assembly rows."""
from .wave5_l_common import wrap

NAME = "func_80001234"


def rows(rng):
    out = []
    if rng.random() < .95:
        out.append(("|", "", "sll $v0, $v0, 2" if rng.random() < .95 else "sll $v0, $v1, 2"))
    if rng.random() < .95:
        out.append(("|", "lhu $v0, 4($a0)", "lhu $v0, 4($a0)"))
    if rng.random() < .95:
        out.append(("|", "lbu $v1, 0($v0)", "lbu $v1, 0x10($v0)"))
    for _ in range(rng.randint(0, 5)):
        out.insert(rng.randint(0, len(out)), (" ", "addu $v0, $v0, $v1", "addu $v0, $v0, $v1"))
    return out


def source(rng, name):
    r, v, o = "ret", "val", "tmp"
    typ = {"r": rng.choice(["s32"] * 5 + ["int", "u32"]), "v": rng.choice(["u32"] * 6 + ["unsigned int", "s32"]), "o": rng.choice(["u8"] * 8 + ["s8"])}
    base = rng.choice(["D_80001000", "D_80002000"])
    addr = "&%s + %s + M2C_FIELD(M2C_FIELD(&%s, void **, 0x4), u16 *, %s)" % (base, rng.choice(["0x10", "16", "1"]), rng.choice(["D_80003000", base]), rng.choice(["0x8", "8"]))
    if rng.random() < .04:
        addr = "&%s + 0x10" % base
    body = ["    %s %s;" % (typ["r"], r), "    %s %s;" % (typ["v"], v), "    %s %s;" % (typ["o"], o)]
    if rng.random() < .95:
        body.append("    %s = %s & 0xFF;" % (v, o))
    body.append("    %s = 0;" % r)
    inner = "        %s = *(u8 *)(%s);" % (o, addr) + rng.choice([""] * 6 + ["\n        foo();", "\n        return 3;"])
    body.append("    if (%s >= %s) {\n%s\n        %s = %s & %s;\n    }" % (v, rng.choice(["5", "0x5", "7u"]), inner, r, o if rng.random() < .96 else "other",
                                                                    rng.choice(["0xFF", "255", "0xff", "0x7F"])))
    body.append("    return %s;" % r)
    pre = rng.choice(["extern M2C_UNK %s;\n" % base] * 3 + [""])
    return wrap(rng, name, "\n".join(body), pre, "s32", "void *arg0")


def make(rng):
    header = rng.choice([""] * 12 + ["typedef volatile u8 vu8;\n", "extern M2C_UNK D_80001000;\n", "#define ret 1\n", "// nothing\n"])
    return [source(rng, NAME), NAME if rng.random() < .96 else "other", header, rows(rng)]


FUNCTIONS = {"measured_byte_clamp.variants": make}
