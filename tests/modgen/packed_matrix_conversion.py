"""Generators for packed_matrix_conversion (tests/module_diff.py): the assembly and draft of tests/test_packed_matrix_conversion.py
with its spelling alternatives (hex/decimal operands, register names, draft variants) and mutations that break each guard."""
from .common import test_constants, mutate

_C = test_constants("packed_matrix_conversion")
ASM, DRAFT = _C["ASM"], _C["DRAFT"]

ASM_EDITS = [
    ("bnez $v0, .Lrows", "bnez $v0, .Lpairs"), ("sw $a0, 0($t1)", "sw $a0, 0($t0)"), ("lui $at, 0x4780", "lui $at, 0x4700"),
    ("addiu $t2, $t2, 16", "addiu $t2, $t2, 32"), ("addiu $t0, $t0, 4", "addiu $t0, $t0, 8"), ("mul.s $f4", "mul.s $f6"), ("$f10", "$f11"),
    ("move $t2, $a0", "addu $t2, $a0, $zero"), ("move $t3, $zero", "addu $t3, $zero, $zero"), ("srl $v1, $a1, 16", "srl $v1, $a1, 0x10"),
    ("lui $t4, 0xFFFF", "lui $t4, (0xFFFF0000 >> 16)"), ("lui $at, 0x4780", "lui $at, (0x47800000 >> 16)"), ("lwc1 $f2, 0($a2)", "lwc1 $f2, ($a2)"),
    ("lwc1 $f2, 0($a2)", "lwc1 $F2, 0($a2)"), ("addiu $t1, $t0, 32", "addiu $t1, $t0, 0x20"), ("jr $ra", "jr $31"), ("nop\n", "nop\n\n"),
    ("move $a3, $zero", "move $a3, $zero # c"), (".Lrows:", "glabel .Lrows\n.Lrows:"), ("slti $v0, $t3, 4", "slti $v0, $t3, 0x4"), ("mfc1 $a0", "mfc1 $4"),
]
SRC_EDITS = [
    ("scale_right;", "scale_right + 1;"), ("65536.0f", "65535.0f"), ("row_start += 0x10", "row_start += 0x20"), ("void convert(void *src", "void convert(char *src"),
    ("s32 *dst", "s32 *src"), ("whole;", "fraction;"), ("pair < 2", "pair < 3"), ("goto again", "goto row"),
    ("s32 *whole;", "char *whole;"), ("s32 *fraction;", "char *fraction;"), ("*whole =", "*(s32 *)whole ="), ("*fraction =", "*(s32 *)fraction ="),
    ("row = 0;\n    row_start = src;", "row_start = src;\n    row = 0;"), ("convert", "convert2"), ("left", "right"),
]


def args(rng):
    asm = mutate(rng, ASM, ASM_EDITS, rounds=(0,) * 4 + (1, 1, 2, 3))
    src = mutate(rng, DRAFT, SRC_EDITS, rounds=(0,) * 3 + (1, 2, 3))
    if rng.random() < .1:
        src = src.replace("}\n", "", 1) if rng.random() < .5 else src.replace("65536.0f", "65536.0f", 1)
    header = rng.choice([""] * 8 + ["#define __repair_matrix_rows matrix", "int x;"])
    return [src, "convert" if rng.random() < .96 else "other", asm, header]


FUNCTIONS = {
    "packed_matrix_conversion.rewrite": args,
    "packed_matrix_conversion.applies": lambda rng: [mutate(rng, ASM, ASM_EDITS, rounds=(0,) * 4 + (1, 1, 2, 3))],
}
