"""Generators for stack_buffer_frame_fit: a buffer `spNN[..]` passed to a call, beside scalar stack locals, and prologue assembly."""
from .common import mutate

SOURCE = '''void f(void *arg0) {
    char sp10[0x10];
    volatile int sp24;

    g(arg0, sp10, 1);
}
'''
ASM = '''glabel f
addiu      $sp, $sp, -0x40
sw         $ra, 0x3C($sp)
sw         $s0, 0x38($sp)
addu       $s0, $a0, $zero
addiu      $a1, $sp, 0x10
jal        g
nop
'''
SRC_EDITS = [("0x10]", "0x20]"), ("0x10]", "16]"), ("0x10]", "0x28]"), ("char sp10", "u16 sp10"), ("char sp10", "s32 sp10"), ("char sp10", "unsigned char sp10"),
             ("char sp10", "unsigned  char sp10"), ("volatile int sp24;", "char sp30[8];"), ("volatile int sp24;", ""), ("volatile int sp24;", "volatile int sp24;\n    u8 sp28;"),
             ("volatile int sp24;", "s32 sp24;\n    f32 sp28;"), ("sp10, 1", "1, 2"), ("sp10, 1", "&sp10[0]"), ("0x10]", "010]"), ("0x10]", "0X10]"), ("void f", "void g"),
             ("g(arg0, sp10, 1);", "g(arg0, sp10, 1); h(sp10);"), ("0x10]", "0]")]
ASM_EDITS = [("0x38", "0x30"), ("0x38", "0x20"), ("0x40", "0x80"), ("0x40", "0x100"), ("0x10", "0x14"), ("addiu      $a1, $sp, 0x10\n", "addiu      $a1, $sp, 0x18\n"),
             ("addiu      $a1, $sp, 0x10\n", ""), ("sw         $s0, 0x38($sp)\n", ""), ("sw         $ra, 0x3C($sp)\n", ""), ("jal        g", "jalr $t9"),
             ("jal        g\n", "sw $a0, 0x14($sp)\nsw $a1, 0x18($sp)\njal g\n"), ("0x38", "070"), ("0x38", "56"), ("0x38", "0x38A"), ("glabel f\n", "glabel f\nsw $s1, 0x34($sp)\n"),
             ("jal        g\nnop\n", "b x\nnop\njal g\nnop\n"), ("0x10", "0x1000")]


def asm_text(rng):
    if rng.random() < .03:
        return ""
    return mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 1, 1, 2, 3))


def args(rng):
    return [mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 0, 1, 1, 2)), "f" if rng.random() < .93 else "g", asm_text(rng)]


def room(rng):
    return [asm_text(rng)]


FUNCTIONS = {"stack_buffer_frame_fit.variants": args, "stack_buffer_frame_fit.room": room}
