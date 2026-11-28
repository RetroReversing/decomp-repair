"""Generators for mips_runtime (tests/module_diff.py): spimdisasm listings of runtime helpers and calls with argument setup."""
from decomprepair import mips_runtime

TEMPS = [f"$t{n}" for n in range(10)]
GEN = ["addiu $sp, $sp, -0x20", "addiu $sp, $sp, -0x018", "addiu $sp, $sp, -16", "sw $ra, 0x14($sp)", "sw $s0, 0x10($sp)", "sw $s1, 0x18($sp)", "lw $v0, 0x10($a0)",
       "lw $a1, 0x20($sp)", "lw $a2, 0x24($sp)", "lw $a3, 0x01($sp)", "lw $t0, 0x28($sp)", "sw $a0, 0x20($sp)", "swc1 $f12, 0x24($sp)", "swc1 $fa0, 0x28($sp)", "lwc1 $f14, 0($a0)", "mtc1 $a2, $f12",
       "mtc1 $zero, $fa1", "ctc1 $a1, $31", "dmtc1 $a0, $f2", "c.lt.s $f12, $f14", "bc1t .L1", "beq $a0, $a1, .L1", "bnez $s0, .L1", "move $a0, $s0", "addu $t0, $a0, $a1", "addu $v0, $t0, $t1",
       "or $t2, $t2, $a0", "lw $v0, 0($a0)", "lw $v0, 4($s0)", "addiu $t1, $zero, 1", "sw $t3, 0x10($sp)", "sw $t4, 0($a0)", "lw $t5, 0($t6)", "sll $t0, $t7, 2", "nop", "j .L2", "b .L3",
       "move $a0, $zero", "lw $a0, 8($a1)", "lw $a1, 12($a1)", "lw $a2, -0x4($t0)", "lw $a3, 0($t0)", "lw $a0, 0x8($v0)", "lw $a1, 0xc($v0)", "lui $t0, 0x8000", "li $t1, 4", "lui $t8, 1",
       "addiu $a2, $t0, 4", "swc1 $ft0, 4($sp)", "sw $fs0, 0($sp)", "add.s $f0, $f12, $f14", "sdc1 $f12, 0x10($sp)", "lw $a0, 0x10($sp)", "lw $v0, 0x1_0($sp)"]
HELPERS = [
    ["ddiv $zero, $a0, $a1", "mfhi $v0", "daddu $v0, $v0, $a1", "bgez $v0, .L1", "bgtz $v0, .L1", "blez $v0, .L1", "ld $a0, 0($sp)", "sd $v0, 8($sp)"],
    ["sw $a0, 0($sp)", "sw $a1, 4($sp)", "sw $a2, 8($sp)", "sw $a3, 12($sp)"],
    ["cvt.l.d $f0, $f12", "ctc1 $t0, $31", "cfc1 $t1, $31", "dmfc1 $v0, $f0", "dsll32 $v0, $v0, 0", "dsra32 $v0, $v0, 0", "dsra32 $v1, $v0, 0"],
]


def row(rng, text):
    k = rng.random()
    if k < .6:
        return "/* %X %08X %08X */  %s" % (rng.getrandbits(12), 0x80001000, rng.getrandbits(32), text)
    if k < .75:
        return "/* c */ " + text
    if k < .85:
        return "    " + text
    return text


def listing(rng, rows):
    out = []
    for r in rows:
        if rng.random() < .04:
            out.append(rng.choice(["glabel func_80001000", "", " ", "/* x */", ".L1:", "endlabel f", "# n", "/* 0 1 2 */ "]))
        out.append(row(rng, r))
    if rng.random() < .04:  # the rare rows Python raises on or reads digits of its own way
        out.insert(rng.randint(0, len(out)), rng.choice(["addiu $sp, $sp, -007", "lw $a0, ٣($sp)", "lw $a1, ٤($v0)", "lw $a2, 01($s0)", "nop */"]))
    sep = rng.choice(["\n", "\n", "\r\n", "\x0b"])
    return sep.join(out) + rng.choice(["", "\n"])


def general(rng):
    return listing(rng, [rng.choice(GEN) for _ in range(rng.randint(0, 14))] + (["jr $ra"] if rng.random() < .4 else []))


def helper_text(rng):
    k = rng.random()
    rows = []
    if k < .6:
        for part in HELPERS:
            if rng.random() < .8:
                rows += [r for r in part if rng.random() < .95]
        rows += [rng.choice(GEN) for _ in range(rng.randint(0, 3))]
        if rng.random() < .1:
            rows.append(rng.choice(["jal f", "jalr $t9", "bal x"]))
        if rng.random() < .05:
            rows += ["nop"] * 70
        rng.shuffle(rows)
    else:
        rows = [rng.choice(GEN) for _ in range(rng.randint(0, 6))]
    asm = listing(rng, rows)
    if rng.random() < .03:
        asm += "\n/* 0 1 2 */ add */"
    return asm


def calls(rng):
    rows = []
    for _ in range(rng.randint(2, 14)):
        reg = rng.choice(TEMPS[:5])
        rows.append(rng.choice([
            f"addu {reg}, $a0, $a1", f"lw {reg}, 0($a0)", f"sw {reg}, 0($sp)", f"sd {reg}, 8($sp)", f"sb {reg}, 0($a0)", f"or {reg}, {reg}, $a1", "jal func_80001000", "jalr $t9",
            f"addiu $a0, {reg}, 4", f"move $a1, {reg}", "nop", f"lui {reg}, 0x8000", f"sll {reg}, {reg}, 2", "jr $ra", f"beq {reg}, $zero, .L1", f"addu $v0, {reg}, $a0",
            f"addiu {reg}, $zero, 1", f"lw $a0, 0({reg})",
        ]))
        if rng.random() < .3:
            rows.append(rng.choice(["jal func_80002000", "jal f"]))
    return listing(rng, rows)


def candidate(rng):
    return [helper_text(rng), rng.choice(["foo", "__mod", "a b", "9x", "", "f1_", "é"])]


def setup_case(rng):
    callee = listing(rng, [rng.choice(["addu $v0, $t0, $t1", "lw $v0, 0($t2)", "sw $t3, 0($a0)", "lw $t4, 0($t1)", "or $t0, $t0, $a0", "sw $t5, 0($sp)", "beq $t6, $zero, .L", "nop", "c.lt.s $f12, $f14", "jal f", "addu $t1, $zero, $t7", "jr $ra"]) for _ in range(rng.randint(0, 7))])
    name = rng.choice(["func_80001000", "f", "a.b"])
    rows = []
    for _ in range(rng.randint(0, 6)):
        rows.append(rng.choice(["addu $t0, $a0, $a1", "lw $t1, 0($a0)", "or $t2, $zero, $a0", "move $t3, $a0", "li $t4, 1", "lui $t5, 0x8000", "addiu $t6, $zero, 1", "jal g", "b x", "j y", "nop",
                                "sw $t0, 0($sp)", "addiu $t7, $a0, 1", "lw $t8, 4($a0)", "sra $t0, $a0, 1"]))
    rows.append(f"jal {rng.choice([name, name, 'other'])}")
    rows.append(rng.choice(["nop", "addiu $t2, $zero, 2", "lw $t1, 4($a0)", "move $t0, $a0"]))
    for _ in range(rng.randint(0, 3)):
        rows.append(rng.choice(["nop", "move $t1, $v0"]))
    return [callee, listing(rng, rows), name]


def pairs(rng):
    rows = []
    for _ in range(rng.randint(0, 3)):
        rows += [rng.choice(["lw $a0, 0x8($v0)", "lw $a1, 0xc($v0)", "lw $a0, 8($t0)", "lw $a1, 12($t0)", "lw $a2, 0($s0)", "lw $a3, 4($s0)", "lw $a3, 4($s1)", "move $a1, $s0",
                             "sw $a0, 0($sp)", "lw $a2, 0x01($s0)", "lw $a2, -4($s0)", "lw $a3, 0($s0)", "lw $a0, 0x8($v0) # c", "jal g", "jalr $t9", "nop", "addu $a3, $a1, $a2"])
                 for _ in range(rng.randint(1, 4))]
        if rng.random() < .5:
            rows.append(rng.choice(["jal func_80001000", "jal bar", "jal 5"]))
    return [listing(rng, rows)]


FUNCTIONS = {
    "mips_runtime.instructions": lambda rng: [rng.choice([general(rng), helper_text(rng), calls(rng)])],
    "mips_runtime.helper": lambda rng: [helper_text(rng)],
    "mips_runtime.specialized_calls": lambda rng: [calls(rng)],
    "mips_runtime.candidate": candidate,
    "mips_runtime.entry_context": lambda rng: [general(rng)],
    "mips_runtime.incoming_arguments": lambda rng: [general(rng)],
    "mips_runtime.temporary_arguments": lambda rng: [rng.choice([general(rng), calls(rng)])],
    "mips_runtime.specialized_argument_setup": setup_case,
    "mips_runtime.word_argument_pairs": pairs,
}
