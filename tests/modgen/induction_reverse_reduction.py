"""Generators for induction_reverse_reduction: the module's own test sources (a goto chain with a reduced variable, a plain
stepped offset), mutated so the reductions, the `for` and `switch` rewrites and the Bail exits are all reached."""
from . import common

C = common.test_constants("induction_reverse_reduction")
SOURCES = [(C["CHAIN"], "menu"), (C["CHAIN"], "menu"), (C["PLAIN"], "walk")]
NO_STEPS = C["CHAIN"].replace("var_s1 += 0xA;\n", "").replace("draw(0xA0, var_s1);", "draw(0xA0, 7);").replace("    var_s1 = 0x50;\n", "")
SOURCES.append((NO_STEPS, "menu"))
EDITS = [
    ("i = 0;", "i = 1;"), ("off += 8;", "off += 4;"), ("i += 1;\n", "i += 1;\n            if (i > 9) break;\n"),
    ("    }\n}\n", "    }\n    use(off);\n}\n"), ("put(i, off);", "off = 3;\n            put(i, off);"),
    ("off += 8;\n            i += 1;", "off += 8;\n            put(0, off);\n            i += 1;"),
    ("var_s1 += 0xA;\n                    } else {\n                        goto block_11;", "var_s1 += 0xA;\n                        var_s1 += 0xA;\n                    } else {\n                        goto block_11;"),
    ("if (var_s0 != 2) {\n                        var_s1 += 0xA;", "if (var_s0 != 2) {\n                        var_s0 += 0;"),
    ("guard_value = (D_limit > 0);\n", ""), ("if (guard_value)", "if (D_limit > 0)"), ("var_s1 = 0x50;", "var_s1 = 0x10;"),
    ("var_s1 = 0x50;", "var_s1 = 80;"), ("var_s1 = 0x50;", "var_s1 = -0x50;"), ("var_s1 = 0x50;", "var_s1 = 010;"),
    ("var_s0 = 0;", "var_s0 = 0x0;"), ("var_s0 += 1;", "var_s0++;"), ("var_s0 += 1;", "var_s0 += 2;"),
    ("while (var_s0 < D_limit)", "while (var_s0 < D_limit + 1)"), ("while (var_s0 < D_limit)", "while (var_s0 <= D_limit)"),
    ("var_s0 != 1", "var_s0 != 3"), ("var_s0 < 2", "var_s0 < 4"), ("var_a0_2 = 0xA6;", "var_a0_2 = 0xA6; tint(1, 2);"),
    ("shown(var_a0_2);", "shown(var_a0_2); shown(var_a0_2);"), ("shown(var_a0_2);", "var_a0_2 = 9;"), ("tint(var_a0, var_a0);", "tint(var_s1, 0);"),
    ("draw(0xA0, var_s1);", "draw(0xA0, var_s1 + 1);"), ("draw(0xA0, var_s1);", "draw(var_s1, var_s1);"), ("draw(0xA0, var_s1);", "arr[var_s1] = 0;"),
    ("var_s1 += 0xA;", "var_s1 += 0xB;"), ("var_s1 += 0xA;", "var_s1 += 0x0A;"), ("done(0xA2);", "done(var_s1);"),
    ("u32 guard_value;", "u32 guard_value;\n    s32 extra;"), ("do {", "do {\n            extra = 4;"), ("goto block_11;", "goto nowhere;"),
    ("block_11:", "block_12:"), ("if (var_s0 == M2C_FIELD(arg0, s32 *, 0x88))", "if (var_s0 == 5)"), ("var_a0 = 0x77;", "var_a0 = 0x77; var_a0 = 0x78;"),
    ("do {", "while (1) {\n            break;\n        }\n        do {"), ("put(i, off);", "put(i, off + 1);"), ("put(i, off);", "put(&off, i);"),
    ("D_count", "n"), ("if (D_count > 0)", "if (n > 0)"), ("if (D_count > 0)", "if (0 < D_count)"), ("if (D_count > 0)", "if (flag)"),
    ("    i = 0;\n", "    i = 0;\n    flag = (D_count > 0);\n"),
]


def args(rng):
    src, name = rng.choice(SOURCES)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < 0.03:
        src = src.replace("}", "", 1)
    return [src, name if rng.random() < 0.97 else "other"]


FUNCTIONS = {"induction_reverse_reduction.variants": args}
