"""Generators for if_tree_switch_repairs: m2c's nested compare tree over one variable (the module's own test source), mutated."""
from . import common

SOURCE = common.test_constants("if_tree_switch_repairs")["SOURCE"]
EDITS = [("if (temp_a0 >= 0x2001)", "if (arg1 >= 0x2001)"), ("        g(D2);\n", "        goto end;\n"), ("    h(arg1 & 0xFF);\n", "    temp_a0 = 5;\n"),
         ("if (temp_a0 != 0) {", "if (temp_a0 >= 0x10) {"), ("0x2000", "8192"), ("0x2000", "-0x2000"), ("0x8000", "0x8000u"), ("temp_a0 != 0x8000", "temp_a0 == 0x8000"),
         ("return 0x2001;", "return 0x2001;\n    }\n    if (temp_a0 == 0x2000) {\n        return 3;"), ("D4 = 1;", "D4 = temp_a0;"), ("D4 = 1;", "temp_a0++;"), ("D4 = 1;", "p = &temp_a0;"),
         ("if (D3 == 1) {", "if (D3 == temp_a0) {"), ("return 1;\n            }\n            D->x", "return 1;\n            } else {\n                return 2;\n            }\n            D->x"),
         ("    h(arg1 & 0xFF);", "    h(arg1 & 0xFF);\n    for (;;) { }"), ("temp_a0 = arg0 & 0xFFFF;", "temp_a0 = arg0 & 0xFFFF;\n    temp_a0 = temp_a0;"),
         ("s32 temp_a0;", "s32 temp_a0, other;"), ("s32 temp_a0;\n", ""), ("    s32 temp_a0;\n\n", "    s32 temp_a0;\n    temp_a0 = 3;\n"), ("0x2001", "0x2002"),
         ("if (temp_a0 != 0) {", "if (temp_a0 != 1) {"), ("return 1;", "return 4;"), ("else", "else"), ("temp_a0 != 0x2000", "temp_a0 < 0x2000"), ("0x2000", "0x07"),
         ("0x2000", "10"), ("0x2000", "-3"), ("if (temp_a0 != 0x2000) {", "label: if (temp_a0 != 0x2000) {"), ("D->x = 0;", "switch (x) { }"), ("D->x = 0;", "D->x = (a[2]);"),
         ("D->x = 0;", "D->x = ((1));"), ("    }\n    h(", "    } else {\n        k();\n    }\n    h("), ("    }\n    h(", "    } else if (x) {\n        k();\n    }\n    h(")]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .1:
        src = src.replace("\n    ", "\n\t", 4)
    if rng.random() < .08:
        src += common.c_text(rng, 8)
    return [src, "f" if rng.random() < .96 else "g"]


FUNCTIONS = {"if_tree_switch_repairs.variants": args}
