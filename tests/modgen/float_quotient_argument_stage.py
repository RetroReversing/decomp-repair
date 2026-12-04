"""Generators for float_quotient_argument_stage (tests/module_diff.py): `f(a, (s32) (temp / D_SCALE));` with a float local read nowhere after."""

CALLS = ["f(a, (s32) (temp / D_SCALE));", "f(a, (s32) (temp * 2.0f));", "f(a, (int) (temp + obj->x));", "g((s32)(temp - x), 1);", "f(a, (s32) (temp / D_SCALE), (s32) (temp2 * 3));",
         "f(a, (u32) (temp / 4));", "y = (s32) (temp / D_SCALE);", "f((s32) (temp / D_SCALE));", "if (f(a, (s32) (temp / s.y))) { b = 1; }", "h(temp);", "temp = 1.5f;",
         "f(a, (s32) (temp2 / D_SCALE));", "f(a, (s32) (temp ^ 3));", "f(a, (s32) (ws / D_SCALE));"]


def args(rng):
    decl = "".join(f"    {rng.choice(['f32', 'f64', 'float', 'double'])} {v};\n" for v in rng.sample(["temp", "temp2"], rng.randint(1, 2)))
    if rng.random() < .3:
        decl += "    s32 ws;\n"
    lines = "\n".join("    " + rng.choice(CALLS) for _ in range(rng.randint(1, 4)))
    if rng.random() < .1:
        lines += "\n    volatile int v;"
    src = f"void func(s32 a, s32 x) {{\n{decl}{lines}\n}}\n"
    return [src, rng.choice(["func"] * 19 + ["zzz"])]


FUNCTIONS = {"float_quotient_argument_stage.variants": args}
