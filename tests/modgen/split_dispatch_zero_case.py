"""Generators for split_dispatch_zero_case (tests/module_diff.py): the assembly and draft of tests/test_split_dispatch_zero_case.py with
register/operand spellings (hex, addu-as-move, glabel lines) and mutations that break each edge, operand, label and draft guard."""
from .common import mutate, test_constants

_C = test_constants("split_dispatch_zero_case")
ASM, DRAFT = _C["ASM"], _C["DRAFT"]

ASM_EDITS = [
    ("j .Lfinish", "j .Lexit"), ("sw $v0, 12", "sw $v0, 16"), ("addiu $v0, $zero, 20", "addiu $v0, $zero, 0x14"), ("addiu $v0, $zero, 21", "addiu $v0, $zero, 22"),
    ("slti $v0, $v1, 21", "slti $v0, $v1, 0x15"), ("move $s0, $a0", "addu $s0, $a0, $zero"), (".Lthird", ".Lsecond"), ("lhu $a3, 26($s0)", "lhu $a3, 28($s0)"),
    ("jal write", "jal fetch"), ("addiu $sp, $sp, 32", "addiu $sp, $sp, 40"), (".Lexit:", "glabel .Lexit\n.Lexit:"), ("lui $a0, %hi(device)", "lui $a0, %hi(other)"),
    ("addiu $v0, $zero, 20", "addiu $v0, $zero, 0"), ("addiu $v0, $zero, 20", "addiu $v0, $zero, 32766"), ("lh $v1, 2($s0)", "lh $v1, 0x2($s0)"),
    ("# x", "# y"), ("nop\n.Lfirst", "nop # c\n.Lfirst"), ("lw $a2, 8($s0)", "lw $a2, 0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF($s0)"),
]
SRC_EDITS = [
    ("status = 0;", "status = 2;"), ("kind != 20", "kind != 21"), ("kind >= 21", "kind >= 22"), ("case 21:", "case 23:"), ("return 0;", "return 1;"),
    ("s16 kind;", "s16 request;"), ("value", "status"), ("goto join", "goto done"), ("join:", "done:"), ("M2C_FIELD(request, s32 *, 12)", "M2C_FIELD(request, s32 *, 13)"),
    ("s32 dispatch", "int dispatch"), ("switch (kind)", "switch (kind + 1)"), ("fetch(&device", "fetch(&other"), ("1, 0x14", "1, 0x14"), ("20", "0x14"), ("21", "0x15"),
]


def args(rng):
    asm = mutate(rng, ASM, ASM_EDITS, rounds=(0,) * 5 + (1, 1, 2))
    src = mutate(rng, DRAFT, SRC_EDITS, rounds=(0,) * 4 + (1, 1, 2))
    if rng.random() < .1:
        src = src.replace("switch", "swatch")
    header = rng.choice([""] * 8 + ["#define kind 1", "#define value 2", "int x;"])
    return [src, "dispatch" if rng.random() < .96 else "other", asm, header]


FUNCTIONS = {
    "split_dispatch_zero_case.rewrite": args,
    "split_dispatch_zero_case.applies": lambda rng: [mutate(rng, ASM, ASM_EDITS, rounds=(0,) * 4 + (1, 1, 2, 3))],
}
