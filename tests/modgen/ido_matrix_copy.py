"""Generators for ido_matrix_copy (tests/module_diff.py): the unrolled IDO float matrix copy and its m2c C."""
from . import common

ASM = '''glabel copy_matrix
or $v0, $zero, $zero
or $a2, $a0, $zero
addiu $a3, $zero, 4
.L1:
or $v1, $a1, $zero
lwc1 $f4, 0($v1)
addiu $a1, $a1, 4
or $v1, $a1, $zero
swc1 $f4, 0($a2)
lwc1 $f6, 0($v1)
addiu $a1, $a1, 4
or $v1, $a1, $zero
swc1 $f6, 4($a2)
lwc1 $f8, 0($v1)
addiu $a1, $a1, 4
or $v1, $a1, $zero
swc1 $f8, 8($a2)
lwc1 $f10, 0($v1)
addiu $v0, $v0, 1
addiu $a1, $a1, 4
addiu $a2, $a2, 0x10
bne $v0, $a3, .L1
swc1 $f10, -4($a2)
jr $ra
or $v0, $a0, $zero
'''
SOURCE = '''void *copy_matrix(void *arg0, void *arg1) {
    s32 var_v0;
    void *temp_v1;
    void *temp_v1_2;
    void *var_a1;
    void *var_a2;
    var_a1 = arg1;
    var_v0 = 0;
    var_a2 = arg0;
    do {
        temp_v1 = var_a1 + 4;
        M2C_FIELD(var_a2, f32 *, 0) = (f32) M2C_FIELD(var_a1, f32 *, 0);
        temp_v1_2 = temp_v1 + 4;
        M2C_FIELD(var_a2, f32 *, 4) = (f32) M2C_FIELD(var_a1, f32 *, 4);
        M2C_FIELD(var_a2, f32 *, 8) = (f32) M2C_FIELD(temp_v1, f32 *, 4);
        var_v0 += 1;
        var_a1 = temp_v1_2 + 4 + 4;
        var_a2 += 0x10;
        M2C_FIELD(var_a2, f32 *, -4) = (f32) M2C_FIELD(temp_v1_2, f32 *, 4);
    } while (var_v0 != 4);
    return arg0;
}
'''
ASM_EDITS = [("$f4", "$f5"), ("lwc1 $f4", "lwc1 $f2"), ("0x10", "16"), ("0x10", "-0x10"), (".L1", ".L2"), ("bne $v0, $a3, .L1", "bne $v0, $a3, nowhere"), ("glabel copy_matrix\n", ""),
             ("or $v0, $a0, $zero\n", "or $v0, $a1, $zero\n"), ("$f10", "$f100"), ("addiu $a1, $a1, 4\n", "addiu $a1, $a1, 8\n"), ("swc1", "sdc1"),
             ("lwc1 $f6, 0($v1)\n", "nop\nlwc1 $f6, 0($v1)\n"), ("\n", "\n# c\n"), ("-4($a2)", "-0x4($a2)")]
SRC_EDITS = [("arg0", "dest"), ("arg1", "srcm"), ("var_v0 != 4", "var_v0 != 5"), ("copy_matrix", "other"), ("void *arg1", "s32 arg1"), ("f32 *, 0", "f32 *, 1"), ("0x10", "16"),
             ("return arg0", "return arg1"), ("temp_v1_2 + 4 + 4", "temp_v1_2 + 8"), ("var_a1", "arg1"), ("void *temp_v1;", "void *temp_v1; int q;"), ("M2C_FIELD(", "FIELD(")]


def applies(rng):
    if rng.random() < .05:
        return [common.c_text(rng)]
    return [common.mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 0, 1, 1, 2))]


def rewrite(rng):
    src = common.mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 0, 1, 1))
    asm = common.mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 0, 0, 1))
    name = rng.choice(["copy_matrix"] * 9 + ["missing"])
    header = rng.choice([""] * 6 + ["void *copy_matrix(void *a, void *b);", "int _m2c_copy_x;", "void other(void);"])
    return [src, name, asm, header]


FUNCTIONS = {"ido_matrix_copy.applies": applies, "ido_matrix_copy.rewrite": rewrite}
