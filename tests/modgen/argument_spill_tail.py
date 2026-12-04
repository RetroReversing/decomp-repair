"""Generators for argument_spill_tail (tests/module_diff.py): parameter slots, goto tails, call sums and one-shot copies, built from the module's docstring."""
from modgen.common import mutate

BASE = """float fn(void *self, s32 arg1, s32 arg2) {
    volatile s32 pad0;
    volatile s32 sp0;
    s32 sp1;
    float t;
    s32 v;
    sp0 = arg1;
    sp1 = arg2;
    if (self == NULL) {
        goto block_25;
    }
    do {
        v = f(self);
        v = arg1;
    } while (0);
    t = g(arg1);
    t = t + h(arg2);
    if (t > 0) {
        goto block_25;
    }
    goto block_26;
block_24:
    v = sp0;
block_25:
    call(sp0, v);
block_26:
    return 1;
}
"""

FORWARD = """float fn(void *self, s32 arg1, s32 arg2) {
    s32 v;
    s32 x;
    do {
        x = f(self);
        v = arg1;
    } while (0);
    call(x, v);
    return 1;
}
"""

FORWARD_EDITS = [
    ("x = f(self);", ""), ("x = f(self);", "x = f(self); y = 2;"), ("call(x, v);", "call(x, v); v = 0;"), ("call(x, v);", "foo();"), ("return 1;", "return v;"),
    ("v = arg1;", "v = arg9;"), ("v = arg1;", "arg1 = 2; v = arg1;"), ("call(x, v);", "p = &v; call(x, v);"), ("    return 1;", "    arg1 = 4;\n    return 1;"),
    ("    return 1;", "    x = 1;"), ("do {", "do { v = 1;"), ("    do {", "L:\n    do {"), ("call(x, v);", "call(x, v, v);"),
]

EDITS = [
    ("    volatile s32 pad0;\n", ""), ("    volatile s32 sp0;", "    s32 sp0;"), ("sp0 = arg1;", "sp0 = arg3;"), ("sp1 = arg2;", "sp1 = arg1;"),
    ("    sp1 = arg2;\n", "    sp1 = arg2;\n    arg2 = 0;\n"), ("t = t + h(arg2);", "t += h(arg2);"), ("t = t + h(arg2);", "t = t - k(t);"), ("t = t + h(arg2);", "t = t * 2;"),
    ("do {\n        v = f(self);\n        v = arg1;\n    } while (0);", "do {\n        v = arg1;\n    } while (0);"),
    ("call(sp0, v);", "call(&sp0, v);"), ("block_26:", "block_27:\n    sp0 = 1;\nblock_26:"), ("    return 1;", "    x = 2;\n    y = 3;\n    return 1;"),
    ("    return 1;", "    return 1; }"), ("goto block_26;", "goto block_24;"), ("v = sp0;", "{ v = sp0; }"), ("call(sp0, v);", "if (v) { call(sp0, v); }"),
    ("self == NULL", "self != NULL"), ("block_25:", "block_25:\n    k1();\n    k2();\n    k3();\n    k4();\n    k5();"),
    ("t = g(arg1);", "t = g(arg1) + 1;"), ("float fn(void *self, s32 arg1, s32 arg2)", "float fn(void *self, s32 arg1, s32 arg2, s32 arg3)"),
    ("v = arg1;", "v = arg2;"), ("v = arg1;", "v = arg1; v = 2;"), ("    } while (0);", "    } while (1);"),
]


def args(rng):
    if rng.random() < .35:
        src = mutate(rng, FORWARD, FORWARD_EDITS, rounds=(0, 0, 1, 1, 2))
    else:
        src = mutate(rng, BASE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["fn"] * 25 + ["nope", "A::fn"])]


FUNCTIONS = {
    "argument_spill_tail.variants": args,
    "argument_spill_tail.slot_variants": args,
    "argument_spill_tail.tail_variants": args,
    "argument_spill_tail.sum_variants": args,
    "argument_spill_tail.forward_variants": args,
}
