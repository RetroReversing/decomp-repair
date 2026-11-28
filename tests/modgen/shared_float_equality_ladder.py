"""Generators for shared_float_equality_ladder (tests/module_diff.py): `if (x == 1.0f) {A} else if (x == 2.0f) {A} else {B}` in
a function with an `f32 x;` local and the target's c.eq.s/bc1t pairs, with the usual spoilers."""
import random

from modgen.float_comparisons_shared_arm import good_asm, asm as any_asm

BODIES = ["a = 1;", "foo(x);", "a = M2C_FIELD(p, s32 *, 4);", "a = 1; b = 2;", "return;", "lbl: a = 2;", "/* c */ a = 3;", "a = __LINE__;", "b = bar(a);"]
VALUES = ["1.0f", "2.0f", "1.0f", "-1.f", ".5F", "0.0f"]


def args(rng):
    var = rng.choice(["x", "x", "x", "y"])
    first = rng.choice(BODIES[:4])
    second = first if rng.random() < .85 else rng.choice(BODIES)
    third = rng.choice(BODIES)
    v1, v2 = rng.choice(VALUES), rng.choice(VALUES)
    mid = rng.choice(["else  if", "else"]) if rng.random() < .1 else "else if"
    tail = rng.choice(["else"] * 9 + ["}"])
    decl = rng.choice([f"f32 {var};"] * 6 + [f"f32 {var}; f32 {var};", f"volatile f32 {var};", "f32 w;"])
    cond2 = f"{var if rng.random() < .9 else 'z'} == {v2}"
    src = (f"void func_80001(void) {{\n    {decl}\n    if ({var} == {v1}) {{\n        {first}\n    }} {mid} ({cond2}) {{\n        {second}\n    }} {tail} {{\n"
           f"        {third}\n    }}\n}}\n")
    if rng.random() < .05:
        src = "#define shared_arm_0 1\n" + src
    if rng.random() < .1:
        src = src.replace("    f32", "#define foo bar\n    f32", 1)
    header = rng.choice(["", "", "", "typedef volatile float f32;", "#define f32 float\n",
                         "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))",
                         "#define M2C_FIELD(expr, type_ptr, offset) 0", "#define bar 1"])
    asm = good_asm(rng) if rng.random() < .85 else any_asm(rng)
    return [src, rng.choice(["func_80001"] * 9 + ["other"]), asm, header]


FUNCTIONS = {"shared_float_equality_ladder.variants": args}
