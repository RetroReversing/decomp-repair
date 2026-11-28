"""Generators for measured_kmc_byte_stride (tests/module_diff.py): measured rows of a masked second call argument or byte-strided lookups."""
from . import common

CALL = ["addiu $sp, $sp, -24", "sw $s0, 16($sp)", "move $s0, $a1", "sw $ra, 20($sp)", "jal lookup", "andi $a1, $s0, 65535", "sb $s0, 14($v0)",
        "lw $ra, 20($sp)", "lw $s0, 16($sp)", "jr $ra", "addiu $sp, $sp, 24"]
BYTE_SB = ["sll $s2, $v0, 2", "lui $at, %hi(table)", "addu $at, $at, $s2", "sb $v0, %lo(table)($at)"]
BYTE_LBU = ["sll $v1, $v1, 2", "lui $at, %hi(pointers)", "addu $at, $at, $v1", "lw $v1, %lo(pointers)($at)", "lui $at, %hi(bytes)",
            "addu $at, $at, $v0", "lbu $v0, %lo(bytes)($at)"]


def rows(rng, KIND):
    kind = KIND
    ops = {"call": CALL, "sb": BYTE_SB, "lbu": BYTE_LBU, "other": ["nop", "jr $ra"]}[kind][:]
    if rng.random() < .1:
        ops[rng.randrange(len(ops))] = rng.choice(["nop", "addiu $sp, $sp, -0x18", "sb $s0, 014($v0)", "sb $s0, 0xe($v0)"])
    rows = [(" ", x, x) for x in ops]
    if kind == "call":
        rows[5] = ("r", ops[5], rng.choice(["andi $a0, $a1, 65535"] * 4 + ["andi $a0, $a1, 0xffff", "x"]))
        if rng.random() < .1:
            rows[5] = (" ", ops[5], ops[5])
    elif kind == "sb":
        rows[0] = ("i", ops[0], rng.choice(["sll $s2, $v0, 4", "sll $s2, $v0, 3"]))
        rows[3] = ("|", ops[3], rng.choice(["sw $v0, %lo(table)($at)", "sh $v0, %lo(table)($at)"]))
    elif kind == "lbu":
        rows[0] = ("i", ops[0], rng.choice(["sll $v1, $v1, 4", "sll $v1, $v1, 3"]))
        rows[6] = ("|", ops[6], rng.choice(["lw $v0, %lo(bytes)($at)", "lh $v0, %lo(bytes)($at)"]))
    pad = [(" ", "nop", "nop")] * (0 if kind == "call" and rng.random() < .9 else rng.choice([0, 6, 10, 10, 20, 55, 70]))
    rows = rows + pad
    if rng.random() < .02:
        rows.insert(0, ("r", "li $a1, 0xg", "li $a1, 0x١"))
    if rng.random() < .1:
        rows.insert(0, (" ", "", "nop"))
    return [tuple(r) for r in rows]


def source(rng, name, kind):
    arg = rng.choice(["second"] * 6 + ["other"])
    sig = rng.choice([f"s32 first, s8 second", "s32 first, s8 second", "s32 first, s16 second", "s8 first, s8 second", "void"])
    field = rng.choice(["14"] * 4 + ["0xe", "0XE", "015", "15"])
    call = rng.choice([f"M2C_FIELD(lookup({arg} & 0xFFFF), s8 *, {field}) = second;", f"M2C_FIELD(lookup({arg} & 0xFFFF), s8 *, {field}) = {arg};",
                       "x = 1;", f"M2C_FIELD(lookup({arg} & 0xFFFF), s16 *, {field}) = second;"])
    proto = rng.choice(["void *lookup();\n", "void *lookup();\n", "s32 lookup();\n", ""])
    byte_body = ([
        "    s32 off;\n    void *base;\n    base = off + &records;\n    *(&table + off) = 2;\n",
        "    s32 off;\n    void *base;\n    base = off + &records;\n    *(&table + other) = 2;\n",
        "    void *entry;\n    entry = *(&pointers + ((index & 0xFFFF) * 0x64));\n    use(entry, *(&bytes + ((index & 0xFFFF) * 0x64)));\n",
        "    void *entry;\n    entry = *(&pointers + ((index & 0xFFFF) * 0x64));\n    use(entry, *(&bytes + ((other & 0xFFFF) * 0x64)));\n",
        "    x = 1;\n"])
    header = rng.choice([""] * 6 + ["void f(s32, s8);", "void g(void);"])
    if kind == "call":
        sig = sig if sig != "void" and rng.random() < .85 else "s32 first, s8 second"
        body = f"    {call}\n"
    elif kind == "sb":
        body = byte_body[0 if rng.random() < .85 else rng.randrange(5)]
        sig = "void"
    else:
        body = byte_body[2 if rng.random() < .85 else rng.randrange(5)]
        sig = "s32 index"
    return f"{proto}void {name}({sig}) {{\n{body}}}\n", header


def args(rng):
    name = rng.choice(["f", "f", "func_80001000"])
    kind = rng.choice(["call", "call", "sb", "lbu", "other"])
    src, header = source(rng, name if rng.random() < .95 else "other", kind)
    return [src, name, header, rows(rng, kind)]


FUNCTIONS = {"measured_kmc_byte_stride.variants": args}
