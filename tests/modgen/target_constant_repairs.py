"""Generators for target_constant_repairs: borrowed C with a sibling's constants, and a target whose immediates differ."""
NAMES = ["f", "func_80001234"]
CONSTS = [0x3C00, 0xC, 0xF00, 0x40, 0x3C, 0x2C00, 0xD, 0x1640, 0xC0, 0x2C, 7, 100, 5, 1, 0, 0x7F]


def lit(rng, v):
    return rng.choice([str(v), "0x%X" % v, "0x%x" % v, str(v) + "U", "0x%XU" % v, str(v) + "L"] if v > 1 else [str(v)])


def args(rng):
    name = rng.choice(NAMES)
    src_vals = rng.sample(CONSTS, rng.randint(1, 6))
    n = len(src_vals)
    tgt = list(src_vals)
    for _ in range(rng.randint(0, n + 1)):
        tgt[rng.randrange(n)] = rng.choice(CONSTS + [rng.randrange(2, 5000)])
    if rng.random() < .1:
        tgt = tgt[:-1] if len(tgt) > 1 else tgt + [9]
    body = []
    for v in src_vals:
        body.append(rng.choice(["    x = %s;", "    y = z * %s + 1;", "    if (a < %s) b = 2;", "    f(%s, 0);"]) % lit(rng, v))
    if rng.random() < .15:
        body.insert(1, "    d = 9.58e-05;")
    if rng.random() < .1:
        body.insert(1, "    /* 0x99 */ s = \"7\";")
    src = "void %s(void) {\n%s\n}\n" % (name, "\n".join(body))
    if rng.random() < .1:
        src += "void g(void) { x = 0x5555; }\n"
    rows = []
    for v in tgt:
        rows.append("%s $v0, $%s, %s" % (rng.choice(["addiu", "ori", "andi", "slti", "addi", "xori", "daddiu"]), rng.choice(["a0", "v0", "sp"] if rng.random() < .1 else ["a0", "v0", "t1"]),
                                         rng.choice([str(v), "0x%x" % v, "-%d" % v] if rng.random() < .15 else [str(v), "0x%x" % v])))
    if rng.random() < .1:
        rows.append("addiu $sp, $sp, -0x18")
    if rng.random() < .05:
        rows.append("addiu $v0, $a0, 010")
    asm = rng.choice(["\n", "\r\n"]).join(rows) + rng.choice(["", "\n"])
    if rng.random() < .05:
        asm = ""
    return [src, name if rng.random() < .96 else "zz", asm]


FUNCTIONS = {"target_constant_repairs.variants": args}
