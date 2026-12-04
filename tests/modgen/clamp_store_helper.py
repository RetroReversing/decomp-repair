"""Generators for clamp_store_helper (tests/module_diff.py): the pad source of tests/test_clamp_store_helper.py, mutated."""
from . import common

PAD = common.test_constants("clamp_store_helper")["PAD"]

EDITS = [("v = x - 50;", "v = x - i;"), ("axes.p[i][1]", "axes.p[i][n]"), ("axes.p[i][1]", "axes.p[i][2]"), ("axes.p[i][1]", "axes.p[i + 1][1]"), ("axes.p[i][1]", "axes.p[(i + 1)][1]"),
         ("axes.p[i][0]", "axes.p[0][0]"), ("axes.p[i][0]", "axes.p[ 3 ][ 0 ]"), ("        *dst = v;\n    }\n}", "        *dst = v;\n        use(v);\n    }\n}"),
         ("        s32 *dst;\n", ""), ("        s32 *dst;\n", "        s16 *dst;\n"), ("        s32 x;\n", "        s16 x;\n"), ("        s32 v;\n", "        u8 v;\n"),
         ("x = D_PADS[i]->stick_y;", "x = foo(i);"), ("x = D_PADS[i]->stick_y;", "x = D_PADS[i++]->stick_y;"), ("x = D_PADS[i]->stick_y;", "x = D_PADS[i]->stick_y;\n        i = 0;"),
         ("dst = axes.p[i][0];", "dst = &g[i];"), ("dst = axes.p[i][0];", "dst = bar(i);"), ("        x = D_PADS[i]->stick_x;\n", ""),
         ("if (x < -50) {", "if (x < -60) {"), ("if (x > 50) {", "if (x > 50 && i) {"), ("v = 0;\n", "v = 0;\n            v += 1;\n"),
         ("*dst = v;", "*dst = v + 1;"), ("*dst = v;", "dst[1] = v;"), ("typedef struct { s32 *p[4][2]; } AxisTable;", "typedef struct { s32 *p[4][3]; } AxisTable;"),
         ("typedef struct { s32 *p[4][2]; } AxisTable;", "typedef struct { s32 *p[4][1]; } AxisTable;"), ("typedef struct { s32 *p[4][2]; } AxisTable;", "typedef struct { s32 *p[4][2]; s32 *q[2][2]; } AxisTable;"),
         ("AxisTable axes = D_TABLE;", "s32 *g[8];\n    AxisTable axes = D_TABLE;"), ("AxisTable axes = D_TABLE;", "s32 *q[2][2];\n    AxisTable axes = D_TABLE;"),
         ("AxisTable axes = D_TABLE;", "{ s32 *q[3][2]; q[0][1] = 0; }\n    AxisTable axes = D_TABLE;"), ("    }\n}", "    }\n    for (i = 0; i < n; i++) {\n        s32 x;\n        s32 v;\n        s32 *dst;\n"
                                                                                  "        x = D_PADS[i]->stick_x;\n        dst = axes.p[i][0];\n        if (x > 50) {\n            v = x - 50;\n        } else {\n            v = 0;\n"
                                                                                  "            if (x < -50) {\n                v = x + 50;\n            }\n        }\n        *dst = v;\n    }\n}"),
         ("        if (x > 50) {\n            v = x - 50;\n        } else {\n            v = 0;\n            if (x < -50) {\n                v = x + 50;\n            }\n        }\n        *dst = v;\n        x = D_PADS[i]->stick_y;",
          "        v = x > 50 ? x - 50 : 0;\n        *dst = v;\n        x = D_PADS[i]->stick_y;"),
         ("void f(s32 n) {", "void f(s32 n) {\n    s32 *dst;"), ("D_PADS", "D_PADS2"), ("extern Pad **D_PADS;", "extern Pad **D_PADS;\nextern s32 *g_tab[8];"), ("else {", "else if (x < 0) {\n            v = 1;\n        } else {")]


def args(rng):
    src = common.mutate(rng, PAD, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["f"] * 15 + ["g"])]


FUNCTIONS = {"clamp_store_helper.variants": args}
