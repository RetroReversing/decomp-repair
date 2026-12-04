"""Generators for m2c_word_table_draft (tests/module_diff.py): the module test's raw m2c draft, mutated so each step fires or not."""
from .common import mutate, test_constants

C = test_constants("m2c_word_table_draft")
DRAFT, ASM = C["DRAFT"], C["ASM"]
EDITS = [("goto block_3;", "goto block_4;"), ("0xFF", "0x80"), ("(s32) (((Rec *) arg0)->slot)", "0"), ("u8 slot;", "s8 slot;"),
         ("s8 tint;", "u8 tint;"), ("extern M2C_UNK D_80100100;\n", ""), ("* 0x32", "* 0x30"), ("* 4)", "* 8)"),
         ("temp_a1 = ", "temp_a1 = 1 + "), ("block_4:", "block_5:"), ("D_80100000", "D_80100400"), ("report(", "show(")]
ASMS = [ASM, ASM, ASM, "lbu $v0, 0x0($v0)\n", "addiu $v0, $zero, 0x80\nsb $v0, 0x10($s0)\n", "addiu $v0, $zero, -3\n", "", "nop\n"]


def args(rng):
    src = mutate(rng, DRAFT, EDITS, rounds=(0, 0, 0, 1, 2))
    name = "f" if rng.random() < .93 else "g"
    asm = rng.choice(ASMS)
    arch = rng.choice(["mips", "mips", "mips", "mipsel", "arm"])
    return [src, name, asm] if arch == "mips" and rng.random() < .5 else [src, name, asm, arch]


FUNCTIONS = {"m2c_word_table_draft.variants": args}
