"""Generators for scaled_copy_in_place (tests/module_diff.py): the module's own loop source (a scaled copy in a do-while with an
assigned-first local), mutated so reads after the statement, nested loops, shifts, parameters and address-taking occur."""
from . import common

LOOP = '''void f(s32 *out, u32 arg0, u32 arg1)
{
    s32 var_a0;
    s32 temp_a0_3;
    u32 var_t4;
    s32 var_t5;

    var_t4 = 0;
    var_t5 = 3;
    do {
        var_a0 = var_t5 + arg0;
        if (var_a0 >= 0x141) {
            var_a0 = 0x140;
        }
        temp_a0_3 = var_a0 * 4;
        out[var_t4] = temp_a0_3 * 2;
        var_t4 += 1;
        var_t5 += arg1;
    } while (var_t4 < 8);
}
'''

NEST = '''void g(s32 *out, u32 arg0)
{
    s32 a;
    s32 b;
    s32 c;
    s32 d;
    s32 i;

    for (i = 0; i < 4; i++) {
        a = arg0 + i;
        b = a * 3;
        out[i] = b;
        while (i < 2) {
            c = i;
            d = c << 1;
            out[0] = d + b;
            i++;
        }
    }
    a = 1;
    b = a * 8;
    out[9] = b;
}
'''

EDITS = [("out[var_t4] = temp_a0_3 * 2;", "out[var_t4] = temp_a0_3 * 2 + var_a0;"),
         ("        var_a0 = var_t5 + arg0;\n", "        out[1] = var_a0;\n        var_a0 = var_t5 + arg0;\n"), ("temp_a0_3 = var_a0 * 4;", "temp_a0_3 = var_a0 << 2;"),
         ("temp_a0_3 = var_a0 * 4;", "temp_a0_3 = arg0 * 4;"), ("temp_a0_3 = var_a0 * 4;", "temp_a0_3 = var_a0 * 4u;"), ("temp_a0_3 = var_a0 * 4;", "temp_a0_3 = var_a0 * 0x4;"),
         ("temp_a0_3 = var_a0 * 4;", "temp_a0_3 = var_a0 * var_t4;"), ("out[var_t4] = temp_a0_3 * 2;", "out[var_t4] = temp_a0_3 * 2; out[1] = &temp_a0_3;"),
         ("    s32 temp_a0_3;\n", "    register s32 temp_a0_3;\n"), ("    s32 temp_a0_3;\n", "    unsigned int temp_a0_3;\n"), ("    s32 temp_a0_3;\n", ""),
         ("    do {\n", "    do { /* c */\n"), ("} while (var_t4 < 8);", "} while (var_t4 < var_a0);"), ("var_a0 = 0x140;", "var_a0 += 0x140;"),
         ("var_t5 += arg1;", "var_t5 += arg1; var_a0 = 1;"), ("        c = i;\n", "        c = i;\n        a = 2;\n"), ("out[0] = d + b;", "out[0] = d + b + a;"),
         ("            i++;", "            i++; a = c;"), ("    a = 1;\n", "    a = 1; b = 0;\n"), ("out[9] = b;", "out[9] = b + a;"),
         ("    for (i = 0; i < 4; i++) {", "    for (i = 0; i < 4; i++)\n    {"), ("d = c << 1;", "d = c << 1; d = c * 2;"),
         ("        a = arg0 + i;\n", "        a = arg0 + i;\n        b = 0;\n"), ("out[i] = b;", "out[i] = b; out[2] = temp.x;")]


def variants(rng):
    r = rng.random()
    src, name = (LOOP, "f") if r < .5 else (NEST, "g") if r < .96 else (common.c_text(rng, 10), "f")
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, name if rng.random() < .97 else "h", ""]


FUNCTIONS = {"scaled_copy_in_place.variants": variants}
