"""Generators for walked_matrix_product (tests/module_diff.py): the walked product of tests/test_walked_matrix_product.py, mutated."""
from . import common

WALK = common.test_constants("walked_matrix_product")["WALK"]

EDITS = [("var_a2 += 1;", "var_a2 += 1; store(sp10, 0);"), ("var_s0 += 0x10;", "var_s0 += 0x20;"), ("var_a1 < 4", "var_a1 < 3"), ("var_a1 < 4", "var_a1 != 4"), ("var_a1 < 4", "var_a1 != 0x4"),
         ("(char *) var_v1) + 0x10", "(char *) var_v1) + 0x14"), ("store(sp10, arg0);", "store(sp10, var_a2);"), ("store(sp10, arg0);", "store(sp50, arg0);"),
         ("var_a0 = var_a2 * 0x10;", "var_a0 = var_a2 * 8;"), ("var_a0 = var_a2 * 0x10;", "var_a0 = var_a2 << 4;"), ("var_a0 = var_a2 * 0x10;", "var_a0 = var_a2 * 16;"),
         ("char sp10[0x40];", "char sp10[64];"), ("char sp10[0x40];", "f32 sp10[16];"), ("char sp10[0x40];", "f32 sp10[4][4];"), ("char sp10[0x40];", "char sp10[0x30];"),
         ("char sp50[0x40];", "u8 sp50[0x40];"), ("char *var_s0;", "s32 *var_s0;"), ("char *var_s0;", "void *var_s0;"), ("var_s0 = sp50;", "var_s0 = (char *) sp50;"), ("var_s0 = sp50;", "var_s0 = &sp50;"),
         ("var_s0 = sp50;", "var_s0 = sp10;"), ("var_v1 = sp90;", "var_v1 = sp10;"), ("var_v1 = sp90;", "var_v1 = sp90;\n    var_v1 = sp90;"), ("var_a2 = 0;", "var_a2 = 1;"), ("var_a1 = 0;", "var_a1 = 0;\n    var_a1 = 0;"),
         ("load(var_s0);", "load(var_s0, 1);"), ("load(var_s0);", "i = var_s0;"), ("load(var_s0);", "load(var_s0 + 1);"), ("load(sp90);", "load(sp90, sp10);"), ("f32 *temp_v0;", "f32 *temp_v0;\n  s32 i;"),
         ("f32 *temp_v0;", "f32 *temp_v0;\n  s32 row;"), ("(f32 *) (((char *) var_s0) + 4)", "(f32 *) (((char *) var_s0) + 0x4)"), ("(*((f32 *) (((char *) var_v1) + 0x30))) * (*((f32 *) (((char *) var_s0) + 0xC)))", "(*((f32 *) (((char *) var_s0) + 0xC))) * (*((f32 *) (((char *) var_v1) + 0x30)))"),
         ("(((*", "((*"), ("temp_v0 = sp10 + var_a0;", "temp_v0 = sp10 + var_a1;"), ("temp_v0 = sp10 + var_a0;", "temp_v0 = (f32 *) (sp10 + var_a0);"), ("var_a0 += 4;", "var_a0 += 8;"), ("var_a0 += 4;", "var_a0++;"),
         ("var_a1 += 1;", "var_a1++;"), ("var_a1 += 1;", "var_a1 = var_a1 + 1;"), ("goto loop_2;", "goto loop_1;"), ("do { var_v1 += 4; } while (0);", "var_v1 += 4;"), ("do { var_v1 += 4; } while (0);", "var_v1 += 4; var_v1 += 4;"),
         ("do { var_v1 += 4; } while (0);", "var_v1 = var_v1 + 4;"), ("  store(sp10, arg0);", "  store(sp10, arg0);\n  var_s0 = 0;"), ("  store(sp10, arg0);", "  store(sp10, arg0);\n  return;"), ("  loop_1:", "  volatile_x();\n  loop_1:"),
         ("*temp_v0 =", "*temp_v0 = (f32) ("), ("f32) (((char *) var_s0) + 0xC))))", "f32) (((char *) var_s0) + 0xC)))))"), ("(*((f32 *) (((char *) var_s0) + 0)))", "M2C_FIELD(var_s0, f32 *, 0)"),
         ("(*((f32 *) (((char *) var_s0) + 8)))", "*(f32 *)(var_s0 + 8)"), ("(*((f32 *) (((char *) var_v1) + 0x20)))", "var_v1->unk20"), ("(*((f32 *) (((char *) var_v1) + 0x20)))", "*(f32 *)var_v1"),
         ("s32 var_a2;", "s32 var_a2;\n  s32 j;"), ("s32 var_a2;", "s32 var_a2;\n  s32 r;\n  s32 c;"), ("void cat(s32 arg0, s32 arg1)", "void cat(s32 arg0, s32 row)"), ("loop_2:", "loop_2: ;"), ("var_a1 = 0;", "var_a1 = 0; /* x */")]


def args(rng):
    src = common.mutate(rng, WALK, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    header = rng.choice([""] * 8 + ["extern s32 i;", "s32 j;\ns32 row;"])
    return [src, rng.choice(["cat"] * 15 + ["other"]), header]


FUNCTIONS = {"walked_matrix_product.variants": args}
