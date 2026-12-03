"""Generators for packed_fixed_matrix_to_float: the measured guMtxL2F target and draft, and the inline paired conversions."""
from . import common

ASM = '\nglabel convert\naddu       $t0, $a1, $zero\naddiu      $t1, $t0, 0x20\naddu       $t3, $zero, $zero\nlui        $t4, (0xFFFF0000 >> 16)\nlui        $at, %hi(D_scale)\nlwc1       $ft0, %lo(D_scale)($at)\naddu       $t2, $a0, $zero\n.Lrows:\naddu       $a3, $zero, $zero\naddu       $a2, $t2, $zero\n.Lpairs:\nlw         $v1, 0x0($t0)\nlw         $a1, 0x0($t1)\naddiu      $t1, $t1, 0x4\nand        $a0, $v1, $t4\nsrl        $v0, $a1, 16\nor         $a0, $a0, $v0\nsll        $v1, $v1, 16\nmtc1       $a0, $fv1\ncvt.s.w    $fv1, $fv1\nmul.s      $fv1, $fv1, $ft0\nand        $v1, $v1, $t4\nandi       $a1, $a1, 0xFFFF\nor         $v1, $v1, $a1\nmtc1       $v1, $fv0\ncvt.s.w    $fv0, $fv0\nmul.s      $fv0, $fv0, $ft0\naddiu      $t0, $t0, 0x4\naddiu      $a3, $a3, 0x1\nslti       $v0, $a3, 0x2\nswc1       $fv1, 0x0($a2)\nswc1       $fv0, 0x4($a2)\nbnez       $v0, .Lpairs\naddiu      $a2, $a2, 0x8\naddiu      $t3, $t3, 0x1\nslti       $v0, $t3, 0x4\nbnez       $v0, .Lrows\naddiu      $t2, $t2, 0x10\njr         $ra\nnop\nendlabel convert\n'
DRAFT = 'extern f32 D_scale;\n\nvoid convert(void *dst, s32 *src) {\n    s32 *whole;\n    u32 *fraction;\n    s32 word;\n    u32 part;\n    s32 pair;\n\n    whole = src;\n    fraction = whole + 0x20;\n    pair = 0;\nloop:\n    word = *whole;\n    part = *fraction;\n    M2C_FIELD(dst, f32 *, 0) = (f32) ((word & 0xFFFF0000) | (part >> 0x10)) * D_scale;\n    M2C_FIELD(dst, f32 *, 4) = (f32) (((word << 0x10) & 0xFFFF0000) | (part & 0xFFFF)) * D_scale;\n    pair += 1;\n    if (pair < 2) {\n        goto loop;\n    }\n}\n'
INLINE = 'void convert(float *out, unsigned int a, unsigned int b) {\n    int i;\n\n    for (i = 0; i < 4; i++) {\n        out[0] = (f32) (s32) ((a & 0xFFFF0000) | (b >> 16)) * (1.0f / 65536.0f);\n        out[1] = (f32) (s32) (((a << 16) & 0xFFFF0000) | (b & 0xFFFF)) * (1.0f / 65536.0f);\n        out += 2;\n    }\n}\n'
SRC_EDITS = [("void convert(", "s32 convert("), ("(b >> 16)", "(*out >> 16)"), ("int i;", "int i;\n    use(&a);"), ("out[0] =", "b ="),
             ("float *out", "float *out, int c"), ("(s32)", "(u32)"), ("(f32)", "(float)"), ("0xFFFF0000", "0xFF00"),
             ("(a << 16)", "(a << 8)"), ("unsigned int a", "int a"), ("out[1] =", "out[2] ="), ("convert", "conv"),
             ("(b & 0xFFFF)", "(b & c)"), ("\n        out[1]", "\n        c = 1;\n        out[1]")]
ASM_EDITS = [("andi       $a1, $a1, 0xFFFF\n", ""), ("%hi(D_scale)", "%hi(D_other)"), ("lwc1       $ft0, %lo(D_scale)($at)", "lwc1       $ft0, %lo(D_other)($at)"),
             ("srl        $v0, $a1, 16", "srl        $v0, $a1, 8"), ("$t4", "$t5"), ("slti       $v0, $t3, 0x4", "slti       $v0, $t3, 0x8"),
             ("lui        $at, %hi(D_scale)\nlwc1       $ft0, %lo(D_scale)($at)", "lui        $at, 0x3780\nmtc1       $at, $ft0"),
             ("addu       $t0, $a1, $zero", "move       $t0, $a1"), ("mul.s      $fv0", "mul.s      $fv1")]
WORDS = [None, None, {"D_scale": 0x37800000}, {"D_scale": 0x3F800000}, {}, {"other": 5}]


def args(rng):
    k = rng.random()
    if k < .45:
        src, asm = DRAFT, ASM
        asm = common.mutate(rng, asm, ASM_EDITS, rounds=(0, 0, 0, 0, 1, 2))
    else:
        src, asm = INLINE, ASM if rng.random() < .3 else ""
    src = common.mutate(rng, src, SRC_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    return [src, "convert" if rng.random() < .96 else "zz", asm, rng.choice(WORDS)]


FUNCTIONS = {"packed_fixed_matrix_to_float.variants": args}
