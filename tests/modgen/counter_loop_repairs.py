"""Generators for counter_loop_repairs: the module's own m2c masked-counter loops (two variables and a single one), mutated."""
from .common import mutate, test_constants

C = test_constants("counter_loop_repairs")
SOURCE, SINGLE = C["SOURCE"], C["SINGLE"]

EDITS_A = [("    var_s0 = 0;\n    var_a0", "    var_s0 = 0;\n    k();\n    var_a0"), ("    var_s0 = 0;\n", "    var_s0 = 1;\n"),
           ("0xFFFF", "0xFF"), ("< 4U", "< 0x10U"), ("< 4U", "< 12"), ("++var_s0;", "var_s0 += 1;"), ("++var_s0;", "var_s0++;"),
           ("++var_s0;", "var_s0 = var_s0 + 1;"), ("++var_s0;", "var_s0 += 2;"), ("    h(var_a0);\n", "    h(var_a0);\n    h(var_a0);\n"),
           ("g(var_a0, 0);", "g(var_a0, 0); g2(var_s0 & 0xFFFF);"), ("g(var_a0, 0);", "g(var_a0, 0); var_a0 = 3;"),
           ("g(var_a0, 0);", "g(var_a0, 0); /* c */"), ("        var_a0 = var_s0 & 0xFFFF;", "        var_a0 = /* c */ var_s0 & 0xFFFF;"),
           ("        var_a0 = var_s0 & 0xFFFF;\n", ""), ("    var_a0 = 0 & 0xFFFF;\n", ""), ("    var_a0 = 0 & 0xFFFF;\n", "    var_a0 = 0 & 0xFFFF; \n  "),
           ("    h(var_a0);", "    h(var_a0, var_s0);"), ("    s32 var_a0;\n", "    s32 var_a0;\n    s32 var_b;\n"),
           ("    h(var_a0);", "    h(var_a0, var_b);"), ("s32 h(s32);", "s32 h(s32, s32);"), ("    h(var_a0);", "    g(1, var_b);"),
           ("while ((u32) (var_s0 & 0xFFFF) < 4U)", "while ((var_s0 & 0xFFFF) < 4U)"), ("} while", "}\n    while"),
           ("void f(void)", "void f(void)"), ("    do {", "    do {\n        x();\n        y();")]
EDITS_S = [("*(temp_v1 + &D_800E097E) = 0;", "g(var_a0);"), ("var_a0 += 1;", "++var_a0;"), ("var_a0 += 1;", "var_a0++;"),
           ("var_a0 = 0;", "var_a0 = 1;"), ("var_a0 = 0;", "var_a0 = 0; var_a0 = 0;"), ("0xFFFF", "0xFF"), ("< 4U", "< 0x20U"),
           ("(var_a0 & 0xFFFF) * 2", "var_a0 & 0xFFFF"), ("    s32 temp_v1;\n", ""), ("    s32 var_a0;\n", "    s32 var_a0;\n    s32 k;\n"),
           ("*(temp_v1", "*(k + temp_v1"), ("        var_a0 += 1;", "        var_a0 += 1;\n        var_a0 += 1;"), ("void f(void)", "void f(void)")]


def args_a(rng):
    return [mutate(rng, SOURCE, EDITS_A, (0, 0, 1, 1, 2, 3)), rng.choice(["f"] * 8 + ["g"])]


def args(rng):
    if rng.random() < .3:
        return [mutate(rng, SINGLE, EDITS_S, (0, 0, 1, 1, 2)), rng.choice(["f"] * 8 + ["g"])]
    return args_a(rng)


FUNCTIONS = {"counter_loop_repairs.variants": args}
