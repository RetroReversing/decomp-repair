"""Generators for gbi_loop_cursor (tests/module_diff.py): the test file's m2c draft of a display-list builder whose cursor is the
caller's (two pointer chains, per-arm cursor advances, a rectangle split over an if/else and its join), the variant with m2c's
hoisted invariants, and mutations of the offsets, advances, names and casts the module checks."""
from .common import mutate, test_constants

C = test_constants("gbi_loop_cursor")
DRAFT = C["DRAFT"]
# the same draft with m2c's names for what the loop pass hoisted (`temp_s1`, `sp14`), as the test file writes it
HOISTED = DRAFT.replace('    s32 *sp4;\n', '    s32 *sp4;\n    u32 temp_s1;\n    u32 sp14;\n').replace(
    '    temp_t7 = (arg5 & 7) << 0x15;\n', '    temp_t7 = (arg5 & 7) << 0x15;\n    temp_s1 = arg4 - 1;\n    sp14 = (u32) arg3 >> 1;\n').replace(
    '(((arg3 - 1) & 0xFFF) | 0xFD080000)', '(((sp14 - 1) & 0xFFF) | 0xFD080000)').replace(
    '    var_t4 += 1;\n', '    if (temp_s1 < var_t4) {\n                var_t4 = temp_s1;\n            }\n            var_t4 += 1;\n')
EDITS = [("var_t1 = var_t1_2 + 0x18", "var_t1 = var_t1_2 + 0x10"), ("M2C_FIELD(var_t0_3, s32 *, 8) = var_a0_2;", "M2C_FIELD(arg0, s32 *, 8) = var_a0_2;"), ("var_t4 += 1;", "var_t4 += var_t1;"),
         ("var_t1_2 = var_t1 + 0x10;", "var_t1_2 = var_t1 + 0x14;"), ("M2C_FIELD(temp_t0, s32 *, -4)", "M2C_FIELD(temp_t0, s32 *, -8)"), ("M2C_FIELD(var_t0, s32 *, 8) = arg1;", ""),
         ("temp_t0 = var_t0 + 8;", "temp_t0 = var_t0 + 0x10;"), ("var_t0 = var_t1 - 4;", "var_t0 = var_t1 - 8;"), ("var_t0 = var_t1 - 4;", "var_t0 = var_t1 - 5;"), ("*sp4 = var_t1;", "*sp4 = var_t4;"),
         ("sp4 = arg0;", "sp4 = arg1;"), ("var_t1 = *arg0;", "var_t1 = *arg1;"), ("temp_a0 = ((var_t4 >> 3) & 0x1FF) << 9;", "temp_a0 = (((s32) (var_t4 + 8) >> 3) & 0x1FF) << 9;"), ("f32 arg6", "f32 arg6, f32 arg7"),
         ("(s32) var_fv0", "var_fv0"), ("var_fv0 = var_t4 * 32.0f;", "var_fv0 = var_t4 * 32.0f;\n                gFlag = 1;"), ("} else {\n                var_t1_2", "} else {\n                temp_a0 = 3;\n                var_t1_2"),
         ("do {", "while (var_t4 < 3);\n        do {"), ("0xE7000000", "0xE6000000"), ("0xE7000000", "0xE9000000"), ("0xFD080000", "0xFD100000"), ("0xE1000000", "0xE1000001"), ("0x04000200", "0x04000100"), ("s32 *arg0", "Gfx **arg0"),
         ("s32 *arg0", "u32 *arg0"), ("var_t4 = arg3;", "var_t4 = arg3;\n    var_t4 = var_t4 + 1;"), ("M2C_FIELD(var_t0_3, s32 *, -4) = 0xE1000000;", "M2C_FIELD(var_t0_3, u32 *, -4) = 0xE1000000;"), ("gFlag", "dl")]


def args(rng):
    base = DRAFT if rng.random() < .6 else HOISTED
    src = mutate(rng, base, EDITS, rounds=(0, 0, 0, 0, 1, 1, 2))
    header = rng.choice(["", "", "", "typedef struct { s32 w0, w1; } Gfx;", "typedef struct { struct { u32 w0; u32 w1; } words; } Gfx;"])
    return [src, "build" if rng.random() < .96 else "nope", header]


FUNCTIONS = {"gbi_loop_cursor.variants": args}
