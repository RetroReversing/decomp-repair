"""Generators for remainder_in_place (tests/module_diff.py): the module's own test sources (a carrier loop, and a bias against the
dividend itself), mutated in bias, shift, multiplier, types and the statements around so both children and spoilers occur."""
from . import common

SOURCE = '''extern char D_80125FA0[];

s32 f(s32 arg0) {
    s32 var_a0;
    s32 var_v0;
    s32 var_v1;

    var_a0 = arg0;
    var_v1 = var_a0 + 1;
    if (D_80125FA0[var_a0] == 0) {
        do {
            var_v0 = var_v1;
            if (var_v1 < 0) {
                var_v0 = var_a0 + 8;
            }
            var_a0 = var_v1 - ((var_v0 >> 3) * 8);
            var_v1 = var_a0 + 1;
        } while (D_80125FA0[var_a0] == 0);
    }
    return var_a0;
}
'''

DIRECT = '''s32 f(s32 a) {
    s32 b;
    s32 r;
    s32 t;
    t = a * 3;
    b = t;
    if (t < 0) b = t + 0xF;
    r = t - ((b >> 4) << 4);
    return r;
}
'''

EDITS = [("var_a0 + 8;", "var_a0 + 9;"), ("    var_v1 = var_a0 + 1;\n    if", "    var_v1 = var_a0 + 2;\n    if"),
         ("    var_a0 = arg0;\n", "    var_a0 = arg0;\n    var_a0 = var_a0 * 2;\n"), ("* 8)", "* 4)"), (">> 3", ">> 2"),
         ("s32 var_v0;", "u32 var_v0;"), ("s32 var_v1;", "s16 var_v1;"), ("s32 var_v1;", "int var_v1;"), ("(var_v0 >> 3) * 8", "(var_v0 >> 3) << 3"),
         ("(var_v0 >> 3) * 8", "(s32)((s32)var_v0 >> 3) * 8"), ("return var_a0;", "return var_a0 + var_v1;"), ("return var_a0;", "return &var_v0;"),
         ("t + 0xF", "t + 15"), ("t + 0xF", "t + 0x0F"), ("t + 0xF", "t + 0xFu"), ("(b >> 4) << 4", "(b >> 4) * 16"), ("(b >> 4) << 4", "(b >> 4) * 0x10"),
         (">> 4", ">> 0"), (">> 4", ">> 31"), ("<< 4", "<< 3"), ("    s32 r;\n", "    s32 r;\n    s32 r;\n"), ("    r = t -", "    r = b -"),
         ("if (t < 0) b = t + 0xF;", "if (t < 0) { b = t + 0xF; }"), ("b = t;\n", "b = t;\n    b = t;\n"), ("s32 b;", "s32 b = 0;"),
         ("var_v1 = var_a0 + 1;\n        } while", "var_v1 = var_a0 + 1;\n            var_v1 += 1;\n        } while"), ("t = a * 3;", "t = a + 010;"),
         ("r = t - (", "r = t - ((s32)"), ("    s32 b;", "    s32 b;\n    s32 z;"), ("var_a0 + 1;\n    if", "var_a0 + 0x1u;\n    if"), ("return r;", "return r + t;")]


def variants(rng):
    r = rng.random()
    src = SOURCE if r < .5 else DIRECT if r < .96 else common.c_text(rng, 10)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, "f" if rng.random() < .97 else "g"]


FUNCTIONS = {"remainder_in_place.variants": variants}
