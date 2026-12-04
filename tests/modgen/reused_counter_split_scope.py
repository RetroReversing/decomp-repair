"""Generators for reused_counter_split_scope (tests/module_diff.py): the module's test function (a switch arm's value sharing a name with a
loop counter's stepped start) mutated so the split plus weighted start fires, and so each guard declines."""
from . import common

SOURCE = '''
void walk(void *arg0, s32 mode, s32 *out) {
    s32 var_s6;
    s32 n;
    s32 *list;
    char *base;
    s32 buf;
    s32 var_a1;
    s32 temp;
    switch (mode) {
    case 3:
        n = M2C_FIELD(arg0, s8 *, 0x9F);
        var_s6 = (n * 3) + 2;
        out[0] = var_s6;
        out[1] = var_s6 + n;
        break;
    }
    temp = M2C_FIELD(arg0, s32 *, 0x10);
    if (temp >= 0) {
        base = &buf;
        var_a1 = temp;
        var_s6 = 0;
        do {
            out[var_a1] = M2C_FIELD(arg0, s32 *, 4) + var_s6;
            var_a1 += 0x20;
            var_s6 += 0xC;
        } while (var_a1 < 0x100);
    }
}
'''
EDITS = [
    ("var_s6 = 0;", "var_s6 = 0x10;"), ("var_s6 = 0;", "var_s6 = temp;"), ("var_s6 += 0xC;", "var_s6 += temp;"), ("var_s6 += 0xC;", "var_s6 += 12;"),
    ("var_s6 += 0xC;", "var_s6++;"), ("        out[1] = var_s6 + n;\n", ""), ("        out[0] = var_s6;\n", ""), ("(n * 3) + 2", "n"),
    ("    switch (mode) {\n    case 3:", "    switch (mode) {\n    case 3:\n    case 4:"), ("        break;\n    }", "        goto top;\n    }"),
    ("    s32 var_s6;\n", "    s32 var_s6;\n    s32 var_s6_b1;\n"), ("        } while (var_a1 < 0x100);", "        } while (var_a1 < 0x100);\n        out[2] = var_s6;"),
    ("walk(", "walk2("), ("    switch (mode) {", "    volatile s32 vv;\n    switch (mode) {"), ("do {", "do { /* c */"),
    ("        var_s6 = 0;\n", "        var_s6 = 0;\n        var_s6 = 1;\n"), ("    if (temp >= 0) {", "    while (temp >= 0) {"),
]
PRELUDE = "#define M2C_FIELD(expr, type_ptr, offset) (((struct { __typeof__(*(type_ptr)0) v; } *)((s8 *)(expr) + (offset)))->v)\n"


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .5:
        src = PRELUDE + src
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, rng.choice(["walk"] * 19 + ["g"]), rng.choice(["", "", "struct S;\n"])]


FUNCTIONS = {"reused_counter_split_scope.variants": args}
