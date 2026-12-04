"""Generators for forwarded_trailing_argument (tests/module_diff.py): the sample of tests/test_forwarded_trailing_argument.py with mutations."""
from .common import mutate, test_constants

_C = test_constants("forwarded_trailing_argument")
ASM, SOURCE = _C["ASM"], _C["SOURCE"]
SRC_EDITS = [
    ("s32 load();", "s32 load(void *);"), ("s32 load();", "s32 load(void);"), ("s32 load();", "s32 load(void *, ...);"), ("load(sp50);", "load(sp50, 1);"),
    ("load(sp10);", "load(sp10, arg1);"), ("load(sp10);", "arg1 = 3; load(sp10);"), ("load(sp50);", "arg2++; load(sp50);"), ("load(sp50);", "foo(&arg2); load(sp50);"),
    ("load(sp50);", "load(sp50);\n  load(sp50);"), ("s32 arg1, s32 arg2", "s32 arg1"), ("s32 arg1, s32 arg2", "s32, s32, s32"), ("s32 arg1, s32 arg2", "..."),
    ("void cat(", "int cat2(void);\nvoid cat("), ("load(sp10)", "load()"), ("s32 load();", "s32 load(void *);\ns32 load(void *);"), ("char sp10[0x40];", "char sp10[0x40];\n  s32 arg3;"),
    ("load(sp50);", "arg2 += 1; load(sp50);"), ("s32 arg0,", "s32 arg0, s32 q,"),
]
ASM_EDITS = [
    ("addu $s1, $a2, $zero", "move $s1, $a2"), ("addu $a1, $s1, $zero", "nop"), ("addu $a1, $s1, $zero", "addiu $a1, $zero, 4"), ("addu $a1, $s1, $zero", "move $a1, $s1"),
    ("jal load", "jal other"), ("jal load\n  nop\n  addiu", "jal load\n  nop\n  beq $a0, $zero, 1f\n  addiu"), ("addiu $a0, $sp, 0x50", "addiu $a0, $sp, 0x50\n  move $a2, $a1"),
    ("addu $s1, $a2, $zero", "addu $s1, $a0, $zero"), ("addu $s1, $a2, $zero", "addu $s1, $a3, $zero"), ("sw $ra, 0x88($sp)", "sw $ra, 0x88($sp)\n  sw $a1, 0x20($sp)"),
    ("nop\n  addiu $a0", "addu $a1, $a1, $zero\n  addiu $a0"), ("  jal load\n  addu", "  jal load\n  jr $ra\n  addu"), ("addu $a0, $s0, $zero", "addu $a0, $s0, $zero\n  move $a1, $a1"),
    ("sw $s1, 0x84($sp)", "sw $s1, 0x84($sp)\n  lw $a1, 0($s0)"), ("glabel cat", ".set noreorder\nglabel cat"), ("jal load", "jal load\n  nop\n  jal load"),
    ("  nop\n  addiu $a0, $sp, 0x50\n  jal load", "  nop\n  addiu $a0, $sp, 0x50\n  jalr $t9"),
]
HEADERS = ["", "", "", "s32 load(void *);", "s32 load(void *, s32);", "s32 load(void *, ...);", "s32 load();", "s32 load(s32 a, s32 b, s32 c);"]
CALLEES = ["", "", "", "s32 load(s32 *a) { return *a; }", "s32 load(s32 *a, s32 b) { return b; }", "s32 load(s32 *a, s32 b) { return b; }\ns32 load(s32 *a, s32 b) { return a; }"]


def args(rng):
    src = mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 1, 1, 2))
    asm = mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 1, 1, 2))
    if rng.random() < .03:
        asm = ""
    return [src, "cat" if rng.random() < .97 else "nope", asm, rng.choice(HEADERS), rng.choice(CALLEES)]


FUNCTIONS = {"forwarded_trailing_argument.variants": args}
