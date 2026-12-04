"""Generators for float_matrix_identity (tests/module_diff.py): the KMC identity-matrix assembly and both m2c draft orientations."""
from . import common

ASM = '''glabel fill
move $a2, $zero
lui $at, 0x3f80
mtc1 $at, $f0
move $a3, $a0
.Lrow:
move $v1, $zero
move $a1, $a0
.Lcol:
bnel $a2, $v1, .Lstep
sw $zero, ($a1)
swc1 $f0, ($a3)
.Lstep:
addiu $v1, $v1, 1
slti $v0, $v1, 4
bnez $v0, .Lcol
addiu $a1, $a1, 4
addiu $a3, $a3, 20
addiu $a2, $a2, 1
slti $v0, $a2, 4
bnez $v0, .Lrow
addiu $a0, $a0, 16
jr $ra
nop
endlabel fill
'''
DRAFT = '''void fill(M2C_UNK32 *input) {
    M2C_UNK32 *base;
    M2C_UNK32 *cursor;
    M2C_UNK32 *diagonal;
    s32 row;
    s32 col;

    base = input;
    row = 0;
    diagonal = base;
    do {
        col = 0;
        cursor = base;
    walk:
        if (row != col) { *cursor = 0; } else { *diagonal = 0x3F800000; }
        col += 1;
        cursor += 4;
        if (col < 4) { goto walk; }
        diagonal += 0x14;
        row += 1;
        base += 0x10;
    } while (row < 4);
}
'''
ASM_EDITS = [("swc1 $f0", "swc1 $f2"), ("bnel $a2, $v1, .Lstep", "bne $a2, $v1, .Lstep"), ("bnez $v0, .Lcol", "bnez $v0, .Lrow"), ("slti $v0, $a2, 4", "slti $v0, $a2, 3"),
             ("addiu $a3, $a3, 20", "addiu $a3, $a3, 16"), ("0x3f80", "16256"), ("0x3f80", "(0x3F800000 >> 16)"), ("($a1)", "0($a1)"), ("($a3)", "0x0($a3)"), ("move $a3, $a0", "addu $a3, $a0, $zero"),
             ("addiu $v1, $v1, 1", "addiu $v1, $v1, 0x1"), ("addiu $a3, $a3, 20", "addiu $a3, $a3, 0x14"), (".Lstep", ".Lcol"), ("\n", "\n/* c */ "), ("$f0", "$F0"), ("mtc1 $at, $f0", "mtc1 $at, $f2\nswc1 $f2, 0($a3)")]
SRC_EDITS = [("col += 1;", "log(col); col += 1;"), ("input", "other"), ("fill", "other"), ("0x14", "20"), ("M2C_UNK32 *base;", "M2C_UNK32 *base2;"), ("walk", "base"),
             ("row = 0;\n    diagonal = base;", "diagonal = base;\n    row = 0;"), ("if (row != col) { *cursor = 0; } else { *diagonal = 0x3F800000; }", "if (row == col) { *diagonal = 0x3F800000; } else { *cursor = 0; }"),
             ("cursor", "row"), ("while (row < 4)", "while (row < 5)"), ("base = input;", "base = input; base = input;"), ("void fill(", "int fill(")]


def applies(rng):
    if rng.random() < .05:
        return [common.c_text(rng)]
    return [common.mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 0, 1, 1, 2))]


def rewrite(rng):
    src = common.mutate(rng, DRAFT, SRC_EDITS, rounds=(0, 0, 0, 1, 1))
    asm = common.mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 0, 0, 1))
    header = rng.choice([""] * 8 + ["#define __repair_matrix_one another", "int x;"])
    return [src, rng.choice(["fill"] * 9 + ["missing"]), asm, header]


FUNCTIONS = {"float_matrix_identity.applies": applies, "float_matrix_identity.rewrite": rewrite}
