"""Generators for mips_local_storage (tests/module_diff.py)."""
INS = ["move", "addiu", "addu", "subu", "lui", "ori", "andi", "sll", "sra", "srl", "lw", "lh", "lhu", "lb", "lbu", "slt", "sltu", "slti", "sltiu",
       "jal", "nop", "sw", "xor", "or"]
REGS = ["$s0", "$s1", "$s7", "$fp", "$s8", "$v0", "$v1", "$t0", "$t9", "$a0", "$sp", "$ra"]


def scalar_destination(rng):
    ins = rng.choice(INS) + rng.choice([" ", "  ", "\t", ""]) + rng.choice(REGS) + rng.choice([",", ", $a0", " "]) + " 0x10"
    return [ins if rng.random() < .9 else rng.choice(["", " move $s0, $a0", "addiu$s0,", "x"])]


def num(rng, v):
    return rng.choice([hex(v), hex(v), str(v)]) if rng.random() < .93 else rng.choice(["0" + str(v), "0x%X" % v, "٣", "0x"])


def spill(rng):
    frame = rng.choice([0x20, 0x28, 0x30, 0x38, 0x18])
    old, new = rng.choice([16, 20, 24, 28, 32, 6, 18]), rng.choice([16, 20, 24, 28, 36, 8])
    reg = rng.choice(["s0", "s1", "ra", "sp", "a0", "v0", "zero"]) if rng.random() < .3 else rng.choice(["s0", "s1", "a0"])
    rows = [[" ", "addiu $sp, $sp, -%s" % rng.choice([hex(frame), str(frame)]), "addiu $sp, $sp, -%s" % hex(frame if rng.random() < .9 else frame + 8)]]
    for op in ["sw", "lw"] if rng.random() < .85 else rng.choice([["sw", "sw"], ["lw"], ["sw", "lw", "sw"]]):
        r2 = reg if rng.random() < .9 else "s2"
        rows.append(["s", "%s $%s, %s($sp)" % (op, reg, num(rng, new)), "%s $%s, %s($sp)" % (op if rng.random() < .95 else "lw", r2, num(rng, old))])
    for _ in range(rng.randint(0, 3)):
        rows.append([" ", "nop", "nop"])
    if rng.random() < .1:
        rows.append(rng.choice([["r", "move $v0, $a0", "move $v1, $a0"], ["s", "jr $ra", "nop"]]))
    if rng.random() < .05:
        rows.append([" ", "addiu $sp, $sp, -0x20", "addiu $sp, $sp, -0x20"])
    rng.shuffle(rows)
    return rows


def register(rng):
    pool = ["$v0", "$v1", "$t0", "$t5", "$t9", "$s0", "$s7", "$a0", "$s8", "$fp"]
    t, c = rng.sample(pool, 2)
    rows = []
    for _ in range(rng.randint(1, 4)):
        tpl = rng.choice(["move {a}, $a1", "addu {a}, $a2, $zero", "lw {a}, 0x10($sp)", "or {a}, {a}, $a0", "sw {a}, 0x8({a})", "nop"])
        x, y = (t, c) if rng.random() < .93 else rng.choice([(t, "$a0"), ("$a0", c), (c, t)])
        rows.append(["r", tpl.format(a=x), tpl.format(a=y) if rng.random() < .95 else tpl.format(a=y) + "x"])
    for _ in range(rng.randint(0, 2)):
        rows.append([" ", "nop", "nop"])
    if rng.random() < .1:
        rows.append(["s", "nop", "nop"])
    rng.shuffle(rows)
    return rows


def read(rng):
    k = rng.random()
    if k < .5:
        rows = spill(rng)
    elif k < .95:
        rows = register(rng)
    else:
        rows = rng.choice([[], [[" ", "nop", "nop"]], [["x", "nop", "nop"]], [["s", "a", "b"]] * 7])
    return [rows]


FUNCTIONS = {"mips_local_storage.scalar_destination": scalar_destination, "mips_local_storage.read": read}


def _read_record(*args):
    """`read` answers a dict (a record); the Rust spells a record as the tuple of its values, in insertion order."""
    from decomprepair import mips_local_storage
    result = mips_local_storage.read(*args)
    return tuple(result.values()) if isinstance(result, dict) else result


WRAPPERS = {"mips_local_storage.read": _read_record}
