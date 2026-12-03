"""Generators for inner_loop_invariant_inline (tests/module_diff.py): the test's tile-rectangle draft with locals set between two loops."""
from .common import mutate

DRAFT = '''extern f64 D_800D2EF0;
void f(f32 *out, u32 arg0, u32 arg1, s32 arg2)
{
    f32 temp_ft1;
    u32 temp_t9;
    u32 var_t4;
    u32 var_t6;
    s32 var_t7;

    var_t6 = 0;
    var_t7 = arg2;
    do {
        var_t4 = 0;
        temp_ft1 = (f32) ((f64) (f32) (s32) var_t6 + D_800D2EF0);
        temp_t9 = var_t7 + (arg0 - var_t6);
        do {
            if (temp_t9 < arg1) {
                out[var_t4] = temp_ft1 * 32.0f;
            }
            var_t4 += 1;
        } while (var_t4 < arg0);
        var_t6 += 1;
        var_t7 += arg1;
    } while (var_t6 < arg0);
}
'''

EDITS = [
    ("var_t4 += 1;\n", "var_t4 += 1;\n            var_t6 += 1;\n"),
    ("var_t6 += 1;\n        var_t7", "out[9] = temp_t9;\n        var_t6 += 1;\n        var_t7"),
    ("temp_t9 = var_t7 + (arg0 - var_t6);", "temp_t9 = g(var_t7);"),
    ("temp_t9 = var_t7 + (arg0 - var_t6);", "temp_t9 = arg1;"),
    ("temp_t9 = var_t7 + (arg0 - var_t6);", "temp_t9 = 5;"),
    ("temp_t9 = var_t7 + (arg0 - var_t6);", "temp_t9 = arg0 ? 1 : 2;"),
    ("temp_t9 = var_t7 + (arg0 - var_t6);", "temp_t9 = &var_t7;"),
    ("temp_t9 = var_t7", "temp_t9 += var_t7"),
    ("    u32 temp_t9;\n", ""),
    ("    f32 temp_ft1;\n", ""),
    ("out[var_t4] = temp_ft1", "out[var_t4] = temp_ft1 + temp_t9"),
    ("    var_t6 = 0;\n", "    var_t6 = 0;\n    temp_t9 = 1;\n"),
    ("do {\n        var_t4", "while (1) {\n        var_t4"),
    ("} while (var_t6 < arg0);", "}"),
    ("temp_ft1 = (f32)", "temp_ft1 = -(f32)"),
    ("            var_t4 += 1;\n        } while (var_t4 < arg0);", "            var_t4 += 1;\n        } while (var_t4 < arg0);\n        out[0] = temp_ft1;"),
    ("u32 var_t4;", "u32 var_t4;\n    s32 temp_s0;"),
    ("var_t7 += arg1;", "var_t7 = temp_ft1;"),
]


def args(rng):
    src = mutate(rng, DRAFT, EDITS, rounds=(0, 0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["f"] * 20 + ["g"]), rng.choice(["", "int x;"])]


FUNCTIONS = {"inner_loop_invariant_inline.variants": args}
