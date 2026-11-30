"""Generators for arm_operand_pre_stage (tests/module_diff.py): an if/else whose arms call one function with a scaled operand."""

DRAFT = '''extern s32 gHiRes;
void rect(s32 *g, s32 x, s32 y, s32 z);
void f(s32 *g, s32 arg0, s32 arg1)
{
    s32 var_t7;
    s32 temp_a1;

    var_t7 = arg0;
    temp_a1 = arg1 * 4;
    if (gHiRes != 0) {
        rect(g, temp_a1, var_t7 * 8, 0x400);
    } else {
        rect(g, temp_a1, var_t7 * 4, 0x400);
    }
}
'''
EDITS = [("var_t7 * 8", "arg0 * 8"), ("gHiRes != 0", "var_t7 = gHiRes"), ("gHiRes != 0", "gHiRes++"), ("gHiRes != 0", "gHiRes == 0"),
         ("    } else {\n        rect(g, temp_a1, var_t7 * 4, 0x400);\n    }",
          "    } else if (arg1) {\n        rect(g, temp_a1, var_t7 * 4, 0x400);\n    } else {\n        rect(g, 0, 0, 0);\n    }"),
         ("var_t7 * 4", "var_t7 << 2"), ("var_t7 * 8", "var_t7 << 3"), ("var_t7 * 8", "temp_a1 * 8"), ("var_t7 * 4", "temp_a1 * 4"), ("temp_a1, var_t7 * 8", "temp_a1 * 8, var_t7 * 8"),
         ("    var_t7 = arg0;", "    var_t7 = arg0;\n    var_t7 += 1;"), ("s32 var_t7;", "u8 var_t7;"), ("s32 var_t7;", "register unsigned  int var_t7;"), ("s32 var_t7;", "float var_t7;"),
         ("rect(g, temp_a1, var_t7 * 4, 0x400);", "other(g, temp_a1, var_t7 * 4, 0x400);"), ("rect(g, temp_a1, var_t7 * 4, 0x400);", "x = rect(g, temp_a1, var_t7 * 4, 0x400);"),
         ("rect(g, temp_a1, var_t7 * 4, 0x400);", "var_t7++; rect(g, temp_a1, var_t7 * 4, 0x400);"), ("rect(g, temp_a1, var_t7 * 4, 0x400);", "rect(g, temp_a1, var_t7 * 4, 0x400)"),
         ("0x400", "var_t7 * 0x10"), ("0x400", "temp_a1 * 2"), ("var_t7 * 8, 0x400", " var_t7 * 8 , 0x400"), ("var_t7 * 4", "var_t7 * 4u"), ("void f", "int f"),
         ("gHiRes != 0", "(gHiRes != 0)"), ("    if (gHiRes", "    if (a) { x(); }\n    if (gHiRes"), ("    }\n}", "    }\n    if (arg1) { rect(g, 1, arg0 * 2, 0); } else { rect(g, 2, arg0 * 3, 0); }\n}"),
         ("s32 temp_a1;", "s32 staged_var_t7;"), ("temp_a1 = arg1 * 4;", "temp_a1 = arg1 * 4; var_t7 = 2;")]


def args(rng):
    src = DRAFT
    for _ in range(rng.choice([0, 0, 1, 1, 2, 3])):
        old, new = rng.choice(EDITS)
        src = src.replace(old, new, 1)
    return [src, rng.choice(["f"] * 14 + ["g"]), rng.choice(["", "", "", "#define staged_var_t7 1", "int staged_var_t7_;"])]


FUNCTIONS = {"arm_operand_pre_stage.variants": args}
