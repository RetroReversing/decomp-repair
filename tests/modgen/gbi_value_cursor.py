"""Generators for gbi_value_cursor (tests/module_diff.py): m2c drafts of a display-list builder whose cursor is a returned
parameter (tests/test_gbi_value_cursor.py): switch arms of sync commands, a shared tail behind a label, mutated."""
from .common import mutate

SYNC = ["0xE7000000", "0xE6000000", "0xE8000000", "0xE9000000"]
EDITS = [("var_v0 = temp_t1;\n", "var_v0 = temp_t1;\n        gMode = M2C_FIELD(arg0, s32 *, 0);\n"), ("goto block_3;", "return arg0;"),
         ("block_3:", "block_3:\n        gMode = 2;"), ("var_v1 = 0;\n        var_a0 = temp_t0;", "var_v1 = 0;"), ("        break;\n    case 2", "    case 2"),
         ("return var_v0;", "return arg0;"), ("void *build(void *arg0", "void *build(s32 *arg0"), ("temp_t1 = temp_t0 + 8;", "temp_t1 = temp_t0 + 0x10;"),
         ("M2C_FIELD(arg0, s32 *, 4) = 0;\n", ""), ("default:\n        var_v0 = arg0;\n        break;", "default:\n        break;"),
         ("void *var_v0;", "void *var_v0;\n    s32 var_v9;"), ("switch (arg1)", "while (arg1)\n    {\n    }\n    switch (arg1)")]


def draft(rng):
    c1, c2, c3 = (rng.choice(SYNC) for _ in range(3))
    tail = rng.choice(["0xE6000000", "0xE9000000"])
    shared = rng.random() < .85
    arm1_store = "        M2C_FIELD(arg0, s32 *, 4) = 0;\n        M2C_FIELD(arg0, s32 *, 0) = %s;\n" % c1
    arm2_store = "        M2C_FIELD(arg0, s32 *, 0) = %s;\n        M2C_FIELD(arg0, s32 *, 4) = 0;\n" % c2
    s = "\nextern s32 gMode;\n\nvoid *build(void *arg0, s32 arg1) {\n    void *temp_t0;\n    void *temp_t1;\n    void *temp_t2;\n    void *var_a0;\n    void *var_v0;\n    s32 var_v1;\n\n    switch (arg1) {\n"
    s += "    case 1:\n        temp_t0 = arg0 + 8;\n" + arm1_store + "        temp_t1 = temp_t0 + 8;\n        var_v1 = 0;\n        var_a0 = temp_t0;\n        var_v0 = temp_t1;\n"
    s += "block_3:\n        M2C_FIELD(var_a0, s32 *, 4) = var_v1;\n        M2C_FIELD(var_a0, s32 *, 0) = %s;\n        gMode = 1;\n        break;\n" % tail
    s += "    case 2:\n        temp_t2 = arg0 + 8;\n" + arm2_store + "        var_v1 = 0;\n        var_a0 = temp_t2;\n        var_v0 = temp_t2 + 8;\n"
    s += ("        goto block_3;\n" if shared else "        break;\n")
    if rng.random() < .3:
        s += "    case 3:\n        var_v0 = arg0 + 8;\n        M2C_FIELD(arg0, s32 *, 0) = %s;\n        M2C_FIELD(arg0, s32 *, 4) = 0;\n        break;\n" % c3
    s += "    default:\n        var_v0 = arg0;\n        break;\n    }\n    return var_v0;\n}\n"
    return s


def args(rng):
    src = mutate(rng, draft(rng), EDITS, rounds=(0, 0, 0, 1, 1, 2))
    return [src, rng.choice(["build"] * 40 + ["nope"]), rng.choice(["", "", "typedef struct { s32 w0, w1; } Gfx;"])]


FUNCTIONS = {"gbi_value_cursor.variants": args}
