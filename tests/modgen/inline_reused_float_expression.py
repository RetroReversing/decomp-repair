"""Generators for inline_reused_float_expression: an `f32 t;` local assigned then stored through M2C_FIELD in adjacent line pairs, with the spoilers."""
NAME = "func_80001234"
MACRO = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))"
GOOD_EXPR = ["M2C_FIELD(arg0, f32 *, 4) * 2.0f", "M2C_FIELD(arg0, f32 *, 8) + 1.0f", "M2C_FIELD(arg0, f32 *, 0xC)", "arg1 * arg2", "1.5f - arg2"]
BAD_EXPR = ["foo(arg0)", "a++", "x == y", "temp_f0 + 1.0f", "arg1 * arg2 /* c */", "a = 3"]
GOOD_CONS = ["M2C_FIELD(arg1, f32 *, 0x10) = %s;", "M2C_FIELD(arg1, f32 *, 0x14) = %s * 2.0f;", "M2C_FIELD(arg1, f32 *, 4) = %s + 1.0f;"]
BAD_CONS = ["M2C_FIELD(arg1, f32 *, 0) == %s;", "bar(%s);", "M2C_FIELD(arg1, f32 *, 0) = %s + %s;", "M2C_FIELD(arg1, f32 *, 0) = %s++;",
            "M2C_FIELD(arg1, f32 *, 4) = 1.0f;", "M2C_FIELD(arg1, f32 *, 4) = foo(%s);"]


def args(rng):
    local = rng.choice(["temp_f0", "temp_f0", "temp_f2"])
    lines = []
    for _ in range(rng.randint(1, 4)):
        expr = rng.choice(GOOD_EXPR if rng.random() < .9 else BAD_EXPR).replace("temp_f0", local)
        cons = rng.choice(GOOD_CONS if rng.random() < .9 else BAD_CONS)
        lines.append(f"    {local} = {expr};\n    " + (cons % ((local,) * cons.count("%s"))) + "\n")
        if rng.random() < .3:
            lines.append(rng.choice(["    if (arg0 != 0) {\n", "    arg3 = 2;\n", "    other = arg1;\n", "    }\n"]))
    decl = rng.choice([f"    f32 {local};\n"] * 16 + [f"    f32 {local};\n    f32 {local};\n", "", f"    f32 {local}, other;\n"])
    mid = rng.choice([""] * 20 + [f"    {local} = 0.0f;\n", f"    use({local});\n"])
    src = f"void {NAME}(void *arg0) {{\n{decl}{''.join(lines)}{mid}}}\n"
    header = rng.choice([MACRO] * 20 + ["", "typedef volatile float f32;", "#define f32 float", "#define foo 1", f"#define {local} 3"])
    prefix = rng.choice([MACRO + "\n"] * 12 + ["", "#define M2C_FIELD(expr, type_ptr, offset) 0\n" + MACRO + "\n"])
    return [prefix + src, rng.choice([NAME] * 20 + ["other"]), header]


FUNCTIONS = {"inline_reused_float_expression.variants": args}
