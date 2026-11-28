"""Generators for leaf_frame_repairs (tests/module_diff.py): MIPS leaf functions with narrow signed locals and an asm listing."""
from . import common


def asm(rng):
    lines = []
    if rng.random() < .8:
        lines.append(rng.choice(["addiu $sp, $sp, -8", "addiu $sp,$sp,-0x10", "addiu $sp, $sp, -16", "addiu $sp, $sp, -0", "addiu  $sp , $sp , -24"]))
    for _ in range(rng.randint(0, 5)):
        lines.append(rng.choice(["lw $t0, 0($a0)", "addu $v0, $t0, $a1", "jr $ra", "nop", "andi $v0, $v0, 0xff",
                                 "sll $t0, $t0, 0x18", "sra $t0, $t0, 0x18", "sra $t1, $t1, 0x10", "lb $t0, 0($a0)", "lh $t0, 2($a0)",
                                 "lbu $t0, 0($a0)", "sw $a0, 0x10($sp)", "sw $ra, ($sp)", "sb $a0, 4($sp)", "jal func_80001000", "jalr $t9"]))
    if rng.random() < .03:
        lines.append("addiu $sp, $sp, -08")
    return rng.choice(["\n", "\n", "\n    "]).join(lines) if rng.random() < .97 else ""


def local(rng):
    kind = rng.choice(["s8", "s16", "s8", "s16", "u8", "int"])
    return rng.choice(["    ", "\t", "", "  "]) + kind + rng.choice([" ", "  "]) + rng.choice(["temp_v0", "var_a1", "m", "x", "mask", "t"]) + ";"


def stmt(rng, names):
    n = rng.choice(names)
    return "    " + rng.choice([
        f"{n} = w & 0xFF00;", f"{n} = w & 0xFF;", f"{n} = (a & 0x80);", f"{n} = 1 << b;", f"{n} += 1;", f"{n}++;", f"--{n};",
        f"{n} = w & 0x8000U;", f"{n} = w & 0x100;", f"{n} = x == 1;", f"{n} |= 3;", f"x = {n} & 0xFF;",
        f"{n} = (w & (0xFF00));", f"{n} = w & 0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF;",
    ])


def source(rng, name):
    locs = [local(rng) for _ in range(rng.randint(0, 4))]
    names = [l.strip().rstrip(";").split()[-1] for l in locs] or ["q"]
    body = "\n".join(locs + [stmt(rng, names) for _ in range(rng.randint(0, 5))])
    if rng.random() < .1:
        body += "\n" + common.c_text(rng, 3)
    pre = rng.choice(["", "", "/* { */\n", "u8 __repair_frame[4];\n"])
    return f"{pre}s32 {name}(s32 a, s32 w) {{\n{body}\n    return 0;\n}}\n"


def args(rng):
    name = rng.choice(["func_80001234", "foo"])
    return [source(rng, name if rng.random() < .95 else "other"), name, asm(rng)]


FUNCTIONS = {"leaf_frame_repairs.variants": args}
