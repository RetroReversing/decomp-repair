"""Generators for inline_reused_float_expression: an `f32 t;` local assigned then stored through M2C_FIELD in adjacent line pairs, with the spoilers."""
NAME = "func_80001234"
MACRO = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))"


def args(rng):
    local = rng.choice(["temp_f0", "temp_f0", "temp_f2"])
    lines = []
    for _ in range(rng.randint(1, 4)):
        expr = rng.choice(["M2C_FIELD(arg0, f32 *, 4) * 2.0f", "M2C_FIELD(arg0, f32 *, 8) + 1.0f", "foo(arg0)", "a++", "x == y",
                           "M2C_FIELD(arg0, f32 *, 0xC)", f"{local} + 1.0f", "arg1 * arg2 /* c */"])
        cons = rng.choice(["M2C_FIELD(arg1, f32 *, 0x10) = %s;", "M2C_FIELD(arg1, f32 *, 0x14) = %s * 2.0f;", "M2C_FIELD(arg1, f32 *, 0) == %s;",
                           "bar(%s);", "M2C_FIELD(arg1, f32 *, 0) = %s + %s;", "M2C_FIELD(arg1, f32 *, 0) = %s++;", "M2C_FIELD(arg1, f32 *, 4) = 1.0f;"])
        n = cons.count("%s")
        lines.append(f"    {local} = {expr};\n    " + (cons % ((local,) * n)) + "\n")
        if rng.random() < .3:
            lines.append(rng.choice(["    if (arg0 != 0) {\n", "    arg3 = 2;\n", "    other = arg1;\n"]))
    decl = rng.choice([f"    f32 {local};\n"] * 8 + [f"    f32 {local};\n    f32 {local};\n", "", f"    f32 {local}, other;\n"])
    mid = rng.choice([""] * 10 + [f"    {local} = 0.0f;\n", f"    use({local});\n"])
    src = f"void {NAME}(void *arg0) {{\n{decl}{''.join(lines)}{mid}}}\n"
    header = rng.choice([MACRO] * 7 + ["", "typedef volatile float f32;", "#define f32 float", "#define foo 1", f"#define {local} 3"])
    prefix = rng.choice([MACRO + "\n"] * 6 + ["", "#define M2C_FIELD(expr, type_ptr, offset) 0\n" + MACRO + "\n"])
    return [prefix + src, rng.choice([NAME] * 9 + ["other"]), header]


FUNCTIONS = {"inline_reused_float_expression.variants": args}
