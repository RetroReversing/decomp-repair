"""Generators for unsigned_minus_one (tests/module_diff.py): s16 members assigned -1 where the target has ori 0xFFFF."""
from . import common

NAMES = ["func_80001000", "init", "f"]
MEMBERS = ["prev", "next", "id", "x", "last"]


def asm(rng):
    if rng.random() < .15:
        return rng.choice(["", "addiu $v0, $zero, -1"])
    return "lw $a0, 0($sp)\n" + rng.choice(["ori $v0, $zero, 0xFFFF", "ori $v0,$zero,0xffff", "ori $t0, $zero, (0xFFFF)", "ori $v0, $zero, 0xFFF", "ori $v0, $zero, 0xFFFFF"])


def source(rng, name):
    structs = []
    for _ in range(rng.randint(1, 3)):
        ms = rng.sample(MEMBERS, rng.randint(1, 4))
        decls = []
        for m in ms:
            t = rng.choice(["s16", "s16", "u16", "s32"])
            if rng.random() < .3:
                decls.append(f"{t} {m}, {rng.choice(MEMBERS)};")
            elif rng.random() < .2:
                decls.append(f"{t} {m}[4];")
            else:
                decls.append(f"{t} {m};")
        structs.append("typedef struct {\n  " + "\n  ".join(decls) + "\n} R;")
    body = []
    for _ in range(rng.randint(0, 5)):
        m = rng.choice(MEMBERS)
        body.append(rng.choice(["p->%s = -1;", "p.%s = - 1;", "{ %s = -1; }", "q = 1; %s = -1;", "p->%s = 1;", "%s = -1;", "p->%s = -1" ]) % m)
    glob = rng.choice(["", "s16 gprev = -1;\n", "s16 prev;\n"])
    return "\n".join(structs) + "\n" + glob + "void %s(R *p) {\n  %s\n}\n" % (name, "\n  ".join(body))


def variants(rng):
    name = rng.choice(NAMES)
    src = source(rng, name) if rng.random() < .95 else common.c_text(rng, 6)
    return [src, name, asm(rng), "mips" if rng.random() < .93 else "arm"]


FUNCTIONS = {"unsigned_minus_one.variants": variants}
