"""Generators for symbol_walk_records (tests/module_diff.py): the test's `table + 0xC0` walk with M2C_FIELD stores."""
from .common import mutate

DRAFT = """extern char table[];

void f(void) {
    s32 v;
    void *var_t1;

    var_t1 = table + 0xC0;
    do {
        M2C_FIELD(var_t1, s32 *, 0) = -1;
        M2C_FIELD(var_t1, s32 *, 8) = 0;
        for (;;) {
            v = g();
            if (v < 0) {
                continue;
            }
            break;
        }
        M2C_FIELD(var_t1, s32 *, 4) = v;
        var_t1 += 0xC;
    } while ((u32) var_t1 < (u32) (table + 0x240));
}
"""

EDITS = [
    ("var_t1 += 0xC;", "if (v) { continue; }\n        var_t1 += 0xC;"),
    ("v = g();", "v = g(var_t1);"),
    ("table + 0xC0", "&table + 0xC0"),
    ("extern char table[];", "extern u8 table[];"),
    ("extern char table[];", "extern s32 table[];"),
    ("0x240", "0x241"),
    ("0xC0", "0xC1"),
    ("0xC0", "0xC"),
    ("0x240", "0xC0"),
    ("var_t1 += 0xC;", "var_t1 += 0;"),
    ("var_t1 += 0xC;", "var_t1 += 012;"),
    ("s32 *, 4", "s16 *, 4"),
    ("s32 *, 8", "f32 *, 8"),
    ("s32 *, 8", "s32 *, 6"),
    ("s32 *, 8", "s32 *, 0"),
    ("s32 *, 8", "f16 *, 8"),
    ("s32 *, 4", "u8 *, 4"),
    ("s32 *, 0", "s32 *, 0x10"),
    ("    void *var_t1;", "    char *var_t1;"),
    ("    void *var_t1;", "    s32 var_t1;"),
    ("    void *var_t1;", "    void *var_t1;\n    s32 table_row;"),
    ("    void *var_t1;", "    void *var_t1;\n    void *p;\n    p = &var_t1;"),
    ("do {\n", "do {\n        g(var_t1);\n"),
    ("(u32) var_t1", "(s32) var_t1"),
    ("        for (;;) {", "        while (1) {"),
    ("var_t1 += 0xC;\n", "var_t1 += 0x6;\n        var_t1 += 0x6;\n"),
    ("var_t1 = table", "var_t1 = other"),
    ("void f(void)", "int h(void)"),
    ("table + 0x240", "table + 0x240UL"),
    ("0xC0;", "0xC0u;"),
]


def args(rng):
    src = mutate(rng, DRAFT, EDITS, rounds=(0, 0, 1, 1, 1, 2, 3))
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"symbol_walk_records.variants": args}
