"""Generators for target_store_sequence: runs of field stores (cast-address and M2C_FIELD forms) and the target's asm stores."""
import random

TYPES = ["s16", "s32", "u8", "f32", "s8", "unsigned char", "short", "u16", "float"]
WIDTH = {"s16": 2, "s32": 4, "u8": 1, "f32": 4, "s8": 1, "unsigned char": 1, "short": 2, "u16": 2, "float": 4}
OPS = {1: "sb", 2: "sh", 4: "sw"}


def store(rng, base, ty, off):
    value = rng.choice(["v", "0", "0x1999", "k", "x", "v", "0", "k", "g()", "n++", "other", "*(s32 *)((char *)(gRec) + 4)", "v + 4"])
    off = rng.choice([str(off), hex(off), str(off), f"0{off}" if off > 7 and rng.random() < .1 else str(off)])
    form = rng.randrange(5)
    if form <= 1:
        return f"(*({ty} *)((char *)({base}) + {off})) = {value};"
    if form == 2:
        return f"M2C_FIELD({base}, {ty} *, {off}) = {value};"
    if form == 3:
        return f"M2C_FIELD({base}, volatile {ty} *, {off}) |= {value};"
    return f"*({ty} *)((char *){base} + {off}) = {value};"


def src(rng):
    base = rng.choice(["gRec", "p", "p"])
    n = rng.randint(2, 7)
    if rng.random() < .85:
        slots = [(rng.choice(TYPES), o) for o in rng.sample([0, 4, 8, 0xC, 0x14, 0x18, 0x1C, 0x20], n)]
    else:
        slots = [(rng.choice(TYPES), rng.choice([0, 0, 2, 4, 8, 0xC, 0x14, 0x18])) for _ in range(n)]
    lines = []
    for ty, off in slots:
        b = base if rng.random() > .03 else "q"
        lines.append("    " + store(rng, b, ty, off))
        if rng.random() < .03:
            lines.append("    other();")
    return "void play(s16 v) {\n    start();\n" + "\n".join(lines) + "\n    done();\n}\n", slots


def args(rng):
    s, slots = src(rng)
    stores = []
    pool = [(WIDTH[t], o) for t, o in slots]
    order = pool[:]
    if rng.random() < .97:
        rng.shuffle(order)
    for w, o in order:
        stores.append(f"    {OPS[w] if w != 4 or rng.random() > .1 else 'swc1'} $v0, {rng.choice([hex(o), str(o)]) if o else rng.choice(['0x0', '', '0'])}(${rng.choice(['v1', 'a0', 'v0', 'v1', 'a0', 'v0', 'v1', 'a0', 'v1'])})")
    if rng.random() < .08:
        stores.insert(rng.randrange(len(stores) + 1), "    lw $v0, 0x4($a0)")
    if rng.random() < .3:
        stores.insert(0, "    sw $ra, 0x14($sp)")
    if rng.random() < .1:
        stores = stores[:1]
    return [s, rng.choice(["play"] * 9 + ["other"]), "\n".join(stores) + "\n"]


FUNCTIONS = {"target_store_sequence.variants": args}
