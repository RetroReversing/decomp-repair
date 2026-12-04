"""Generators for measured_coordinate_staging (tests/module_diff.py): the fixed-point update, its typedef header and measured rows."""
from . import common

HEADER = '''typedef signed char s8; typedef signed short s16; typedef unsigned short u16;
typedef signed int s32; typedef unsigned int u32;'''
SOURCE = '''#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern s32 state;
void f(void *src, void *dst) {
    void *origin;
    u16 cy;
    s32 cx;
    s32 vy;
    s16 result;
    void *object;
    origin = M2C_FIELD(M2C_FIELD(&state, void **, 32), void **, 24);
    cy = M2C_FIELD(origin, u16 *, 14);
    cx = (s16) M2C_FIELD(origin, u16 *, 12) / 2;
    M2C_FIELD(dst, u16 *, 16) = (u16) (cx + ((s32) ((s16) (cx - M2C_FIELD(src, u16 *, 16)) * 25) >> 5));
    vy = (s32) ((s16) cy + ((u32) (cy << 16) >> 31)) >> 1;
    object = M2C_FIELD(dst, void **, 12);
    result = vy + ((s32) ((s16) (vy - M2C_FIELD(src, u16 *, 18)) * 25) >> 5);
    M2C_FIELD(dst, s16 *, 18) = result;
    consume(object, result);
}
'''
OPS = ['lw $a3, 24($t2)', 'lhu $v1, 16($a0)', 'lhu $v0, 12($a3)', 'lhu $a0, 18($a0)', 'lhu $a3, 14($a3)', 'lw $a3, 12($a1)', 'sra $v0, $v0, 5']
SRC_EDITS = [("object = M2C_FIELD", "other(); object = M2C_FIELD"), ("consume(object, result);", "consume(object, cy);"), ("u16 cy;", "volatile u16 cy;"), ("u16 cy;", "int cy;"),
             ("u16 cy;", "s32 cy;"), ("16)", "18)"), ("cy", "cx2"), ("void f(void *src, void *dst)", "void f(void *dst, void *src)"), ("f(", "g("), ("* 25", "* 0x19"),
             ("(s16) M2C_FIELD(origin, u16 *, 12)", "M2C_FIELD(origin, u16 *, 12)"), ("    s16 result;\n", ""), ("u16 *, 18", "u16 *, 16"), (">> 5", ">> 6"),
             ("    cy = ", "    /* c */ cy = "), ("origin = ", "{ origin = "), ("cx = (s16)", "cx = (s32)"), ("#define M2C_FIELD(expr, type_ptr, offset)", "#define M2C_FIELD(e, type_ptr, offset)"),
             ("(s8 *)(expr)", "(s8*)(expr)"), ("u16 cy;", "u16 cy; u16 cy2;"), ("result;\n    consume", "result;\n    cy;\n    consume")]
HEAD_EDITS = [("typedef signed char s8;", "typedef char s8;"), ("typedef signed short s16;", "typedef short int s16;"), ("typedef unsigned int u32;", ""),
              ("typedef unsigned short u16;", "typedef unsigned short u16; typedef unsigned short u16;"), ("s32", "s32x"), ("typedef", "#define cy volatile_value\ntypedef"),
              ("typedef signed int s32;", "typedef int s32;"), ("\n", "\n#undef M2C_FIELD\n"), ("typedef", "#define origin 1\ntypedef"), ("typedef", "#define __repair_srcy 1\ntypedef")]


def variants(rng):
    src = common.mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 0, 0, 1, 1, 2))
    header = common.mutate(rng, HEADER, HEAD_EDITS, rounds=(0, 0, 0, 0, 0, 1, 1))
    ops = list(OPS)
    for _ in range(rng.choice([0, 0, 0, 0, 1, 2])):
        k = rng.randrange(len(ops))
        ops[k] = rng.choice([ops[k].replace("5", "6"), ops[k].replace("16", "0x10"), "nop", ops[k].replace("24", "0x18"), ops[k].replace("$a3", "$v0")])
    if rng.random() < .1:
        ops.pop(rng.randrange(len(ops)))
    rows = [("r", op, "") if rng.random() < .9 else ("r", "", op) for op in ops]
    return [src, rng.choice(["f"] * 9 + ["g"]), header, rows]


FUNCTIONS = {"measured_coordinate_staging.variants": variants}
