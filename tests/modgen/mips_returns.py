"""Generators for mips_returns (tests/module_diff.py): spimdisasm listings of small functions that return in $v0."""
from decomprepair import mips_returns

BODY = ["addiu $sp, $sp, -0x18", "sw $ra, 0x14($sp)", "lw $v0, 0x10($a0)", "move $v0, $a1", "addu $v0, $a0, $a1", "or $v0, $a1, $zero", "or $v0, $a1, $a2",
        "lw $v0, 4($sp)", "addiu $v0, $zero, 1", "lui $v0, 0x8000", "mfc1 $v0, $f0", "dmfc1 $v0, $f2", "cfc1 $v0, $31", "sw $v0, 0x10($sp)", "swc1 $f0, 0x10($sp)", "nop",
        "jal func_80001000", "mtc1 $a0, $f12", "move $v0, $ra", "move $v0, $sp", "move $v0, $zero", "move $v0, $v0", "beqz $a0, .L1", "j .L2", "b .L3", "jalr $t9",
        "lwc1 $f0, 0($a0)", "mult $a0, $a1", "mflo $v0", "sll $v0, $a0, 2", "slt $v0, $a0, $a1", "syscall", "# only", "addu $v1, $a0, $a1", "bal func_2", "lw $v1, 0($a0)",
        "move $v0, $a0 # copy", "addiu $sp, $sp, 0x18", "sw $v0, 0($a1)", "jr $t9", "lui $v0, 0x4000"]


def listing(rng, body=None, tail=True):
    rows = list(body) if body is not None else [rng.choice(BODY) for _ in range(rng.randint(0, 8))]
    if tail:
        rows += ["jr $ra", rng.choice(["nop", "addiu $sp, $sp, 0x18", "move $v0, $a1"])]
    out = []
    pc = 0x80001000
    for k, r in enumerate(rows):
        if rng.random() < .03:
            out.append(rng.choice(["glabel func_80001000", "", "  ", "endlabel func", "/* 0 80001000 */ nop", "/* 0 80001000 00000000 */"]))
        out.append("/* %X %08X %08X */  %s" % (k * 4, pc + 4 * k, rng.getrandbits(32), r))
    sep = rng.choice(["\n", "\n", "\r\n", "\x0b"])
    return sep.join(out) + rng.choice(["", "\n"])


def result(rng):
    k = rng.random()
    if k < .5:
        body = rng.choice([
            ["lw $v0, 0x10($a0)"], ["move $v0, $a1"], ["addu $v0, $a0, $a1"], ["or $v0, $a1, $zero"], ["mfc1 $v0, $f0"], ["jal f", "nop", "move $v0, $a1"],
            ["jal f", "move $v0, $a1"], ["addiu $v0, $zero, 1"], ["move $v0, $a1", "sw $v0, 0($a1)"], ["move $v0, $ra"], ["sw $a0, 4($sp)"], [],
        ])
        if rng.random() < .4:
            body = [rng.choice(BODY) for _ in range(rng.randint(0, 3))] + body
        asm = listing(rng, body)
    else:
        asm = listing(rng)
    caller = ""
    name = ""
    if rng.random() < .6:
        name = rng.choice(["func_80001000", "f", "a.b", "x+y"])
        rows = []
        for _ in range(rng.randint(0, 3)):
            rows.append(rng.choice(["nop", "addiu $a0, $zero, 1", "move $a1, $v0"]))
        rows.append(f"jal {rng.choice([name, name, name + 'x', 'other'])}")
        rows.append("nop")
        for _ in range(rng.randint(0, 5)):
            rows.append(rng.choice(["nop", "move $a0, $v0", "addu $a0, $v0, $zero", "sw $v0, 0($sp)", "mtc1 $v0, $f12", "lw $v0, 0($a0)", "jal g", "beqz $v0, .L", "lw $a0, 0($v0)",
                                    "jr $ra", "addiu $a1, $a1, 1", "mtc1 $a0, $f0", "# c", "move $v0, $zero", "sw $v0, 4($sp)", "swc1 $f0, 0($v0)", "b x", "sll $a0, $v0, 2"]))
        if rng.random() < .4:
            rows += [f"jal {name}", "nop", "nop", "move $a0, $v0"]
        caller = listing(rng, rows, tail=False)
    return [asm, caller, name] if rng.random() < .95 else [asm, "", ""]


def stack_store(rng):
    rows = []
    for _ in range(rng.randint(0, 6)):
        rows.append(rng.choice(["jal func_80001000", "jalr $t9", "bal f", "swc1 $f12, 0x10($sp)", "swc1 $f0, 16($sp)", "swc1 $f0, 0x10($a0)", "swc1 $f0,0x10($sp)", "nop", "jalx f",
                                "swc1 $f0, 0x10($sp) # c", "swc1 $f0, 0x1G($sp)", "jal", "balx f"]))
    return [listing(rng, rows, tail=False)]


FUNCTIONS = {
    "mips_returns.instructions": lambda rng: [listing(rng)],
    "mips_returns.result": result,
    "mips_returns.stack_call_store": stack_store,
}
