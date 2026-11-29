"""Generators for counter_increment_split (tests/module_diff.py): the push onto a counted array of tests/test_counter_increment_split.py, mutated."""
from . import common

HEADER = 'extern s32 D_800B7690;\nextern char D_801407C8[];\n'
PLAIN = HEADER + '''void func_80048374(s32 arg0) {
    void *temp_v1;

    if (D_800B7690 >= 0x100) {
        func_800899DC();
    }
    { u8 *bp = D_801407C8; temp_v1 = bp + D_800B7690 * 8; }
    M2C_FIELD(temp_v1, s8 *, 4) = 0;
    M2C_FIELD(temp_v1, s32 *, 0) = arg0;
    D_800B7690 += 1;
}
'''
SCAFFOLD = PLAIN.replace('    { u8 *bp', '    do {\n    { u8 *bp').replace('    D_800B7690 += 1;', '    } while (0);\n    D_800B7690 += 1;')

EDITS = [("D_800B7690 += 1;", "D_800B7690 = D_800B7690 + 1;"), ("D_800B7690 += 1;", "D_800B7690++;"), ("D_800B7690 += 1;", "++D_800B7690;"), ("D_800B7690 += 1;", "D_800B7690 = 1 + D_800B7690;"),
         ("D_800B7690 += 1;", "D_800B7690 -= 2;"), ("D_800B7690 += 1;", "D_800B7690 = D_800B7690 * 2;"), ("D_800B7690 += 1;", "D_800B7690 += 0x10;"),
         ("M2C_FIELD(temp_v1, s32 *, 0) = arg0;", "M2C_FIELD(temp_v1, s32 *, 0) = D_800B7690;"), ("M2C_FIELD(temp_v1, s32 *, 0) = arg0;", "temp_v1->x = 5;"),
         ("M2C_FIELD(temp_v1, s32 *, 0) = arg0;", "if (arg0) break;\n    M2C_FIELD(temp_v1, s32 *, 0) = arg0;"), ("M2C_FIELD(temp_v1, s32 *, 0) = arg0;", "((s32 *)temp_v1)[0] = 7;"),
         ("M2C_FIELD(temp_v1, s32 *, 0) = arg0;", "M2C_FIELD(temp_v1, s32 *, 0) = 3;"), ("M2C_FIELD(temp_v1, s32 *, 0) = arg0;", "M2C_FIELD(temp_v1, s32 *, 0) = arg0;\n    M2C_FIELD(temp_v1, s32 *, 8) = arg0;"),
         ("M2C_FIELD(temp_v1, s8 *, 4) = 0;", "*(s8 *)(temp_v1 + 4) = 0;"), ("M2C_FIELD(temp_v1, s8 *, 4) = 0;", "temp_v1[1] = 0;"), ("M2C_FIELD(temp_v1, s8 *, 4) = 0;", "other = 0;"),
         ("M2C_FIELD(temp_v1, s8 *, 4) = 0;", "lbl:\n    M2C_FIELD(temp_v1, s8 *, 4) = 0;"), ("void *temp_v1;", "void temp_v1;"), ("void *temp_v1;", "void *temp_v1;\n    s32 count_next;"),
         ("temp_v1 = bp + D_800B7690 * 8;", "temp_v1 = bp + 8;"), ("extern s32 D_800B7690;", "extern volatile s32 D_800B7690;"), ("extern s32 D_800B7690;", "extern u8 D_800B7690;"),
         ("extern s32 D_800B7690;", "extern s32 D_800B7690[2];"), ("extern s32 D_800B7690;", "extern unsigned int D_800B7690;"), ("void func_80048374(s32 arg0)", "void func_80048374(s32 arg0, s32 D_800B7690)"),
         ("    void *temp_v1;", "    void *temp_v1;\n    s32 D_800B7690;"), ("    D_800B7690 += 1;", "    h();\n    D_800B7690 += 1;"), ("arg0", "12")]


def args(rng):
    base = SCAFFOLD if rng.random() < .3 else PLAIN
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    header = rng.choice(["", "", "extern s32 D_800B7690;\n", "extern s16 D_800B7690;\n"])
    return [src, rng.choice(["func_80048374"] * 15 + ["other"]), header]


FUNCTIONS = {"counter_increment_split.variants": args}
