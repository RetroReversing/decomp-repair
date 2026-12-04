"""Generators for aligned_allocator_request (tests/module_diff.py): the staged aligned-request assembly and its m2c C."""
from . import common

ASM = '''lw $v0, 16($sp)
mult $a3, $v0
mflo $a3
lw $v1, 8($a2)
lw $v0, 0($a2)
addiu $a0, $zero, -16
lw $a1, 4($a2)
addu $v0, $v0, $v1
addiu $a3, $a3, 15
and $a3, $a3, $a0
addu $a0, $a1, $a3
sltu $v0, $v0, $a0
bnez $v0, .L80001
move $t0, $zero
move $t0, $a1
sw $a0, 4($a2)
.L80001:
jr $ra
move $v0, $t0
'''
SOURCE = '''u32 alloc_aligned(s32 arg0, s32 arg1, void *arg2, s32 arg3, s32 arg4) {
    u32 end;
    u32 start;
    u32 result;
    start = M2C_FIELD(arg2, u32 *, 4);
    end = start + (((arg3 * arg4) + 0xF) & ~0xF);
    result = 0;
    if ((u32) (M2C_FIELD(arg2, s32 *, 0) + M2C_FIELD(arg2, s32 *, 8)) >= end) {
        result = start;
        M2C_FIELD(arg2, u32 *, 4) = end;
    }
    return result;
}
'''
ASM_EDITS = [("addiu $a0, $zero, -16", "addiu $a0, $zero, -0x10"), ("addu $v0, $v0, $v1", "addu $v0, $v0, $zero"), ("mflo", "mfhi"), ("sltu", "slt"),
             ("move $t0, $zero", "addu $t0, $zero, $zero"), ("lw $v0, 16($sp)", "lw $v0, 0x10($sp)"), ("16($sp)", "20($sp)"), ("\n.L80001", "\nglabel x\n.L80001"),
             ("bnez $v0, .L80001", "bnez $v0, .L80002"), ("addiu $a3, $a3, 15", "addiu $a3, $a3, 0xf"), ("$a2", "$6"), ("\n", "\n# c\n"), ("jr $ra", "jr $31")]
SRC_EDITS = [("arg0, s32 arg1, ", ""), ("u32 end;", "u32 start;"), ("result", "end"), ("alloc_aligned", "other"), ("~0xF", "~0x1F"), ("arg3 * arg4", "arg4 * arg3"),
             ("M2C_FIELD", "FIELD"), ("u32 alloc", "s32 alloc"), ("void *arg2", "int *arg2"), ("start;\n    u32 result", "start;\n    u32 res2"), ("result", "__repair_alloc_size")]


def applies(rng):
    asm = common.mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .01:  # beyond 128 bits: left to Python
        asm = asm.replace("addiu $a3, $a3, 15", "addiu $a3, $a3, 0x" + "f" * 40)
    return [asm if rng.random() < .92 else common.c_text(rng)]


def rewrite(rng):
    src = common.mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 0, 1, 1))
    asm = common.mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 0, 0, 1))
    return [src, rng.choice(["alloc_aligned"] * 9 + ["missing"]), asm, rng.choice([""] * 8 + ["#define x 1", "__repair_alloc_size"])]


FUNCTIONS = {"aligned_allocator_request.applies": applies, "aligned_allocator_request.rewrite": rewrite}
