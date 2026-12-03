"""Generators for ido_packed_stack_word: the measured IDO listing (2 or 3 packed fields) and the m2c draft, with small mutations."""
from . import common

K = common.test_constants("ido_typed_drafts")
ASM, C = K["STACK_WORD_ASM"], K["STACK_WORD_C"]
THIRD = "lb $t0, 42($sp)\nandi $t2, $t0, 65287\nori $t3, $t2, 32\nsb $t3, 42($sp)\nlui $a0, (0x04002200"
ASM_EDITS = [("65283", "65280"), ("lw $a1, 40", "lw $a1, 44"), ("-48", "-0x30"), ("sra $t8, $t7, 26", "sra $t8, $t7, 25"),
             ("sb $t1, 41($sp)", "sb $t1, 43($sp)"), ("sw $zero, 40", "sw $zero, 36"), ("jr $ra", "jr $t0"), ("$sp", "$29"), ("$a0", "$4"),
             ("nop", "or $at, $at, $at"), ("addiu $sp, $sp, 48", "addiu $sp, $sp, 56")]
C_EDITS = [("0x04002200", "0x4002200"), ("0x1A", "0x19"), ("unksp29", "unksp2B"), ("write_word", "other"), ("s32 left, s32 right", "s32 left"),
           ("(s32) sp28;", "(s32) sp28 ;"), ("0x04970000", "0x04970001"), ("void f", "int f"), ("    sp28 = 0;\n", "    sp28 = 1;\n")]


def make(rng):
    asm, c = ASM, C
    third = rng.random() < .5
    if third:
        c = c.replace("    write_word(0x04002200", "    unksp2A = (unksp2A & 0xFF07) | 0x20;\n    write_word(0x04002200")
        asm = asm.replace("lui $a0, (0x04002200", THIRD)
    asm = common.mutate(rng, asm, ASM_EDITS, rounds=(0, 0, 0, 1, 1))
    c = common.mutate(rng, c, C_EDITS, rounds=(0, 0, 0, 1, 1))
    if rng.random() < .1:
        c = c.replace("f(", "g(", 1)
    if rng.random() < .15:
        asm = "\n".join(f"/* {0x1000 + 4 * k:X} {0x80001000 + 4 * k:08X} {0x27BDFFD0 + k:08X} */  {x}" for k, x in enumerate(asm.strip().split("\n")))
    header = rng.choice([""] * 6 + ["extern int unksp29;", "void f(s32, s32);", "int _m2c_packed_word;"])
    return c, asm, header


def rewrite(rng):
    c, asm, header = make(rng)
    return [c, "f", asm, header]


def applies(rng):
    return [make(rng)[1]]


FUNCTIONS = {"ido_packed_stack_word.rewrite": rewrite, "ido_packed_stack_word.applies": applies}
