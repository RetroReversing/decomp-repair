"""Generators for float_literal_call_inline (tests/module_diff.py): MIPS functions holding a float literal in a dead f32 local for
the next call, with the variants the module declines (live after the call, volatile, macros, member use, comments, two uses)."""

LITS = ["1.0f", "0.5f", "-2.25f", "3.f", "+10.0F", "100.0f", "1.5", "7"]
CALLS = ["osSetTime", "func_80001000", "set_scale", "gfx_cmd", "mtx_scale"]


def args(rng, local):
    parts = [local] + [rng.choice(["0", "a", "b", "1.0f", "arg0"]) for _ in range(rng.randint(0, 2))]
    rng.shuffle(parts)
    return ", ".join(parts)


def function(rng):
    n = rng.randint(1, 3)
    locals_ = [f"f_{k}" for k in range(n)]
    decl = "".join(f"    f32 {l};\n" for l in locals_)
    body = ""
    for l in locals_:
        for _ in range(rng.randint(1, 2)):
            call = rng.choice(CALLS)
            body += f"    {l} = {rng.choice(LITS)};\n    {call}({args(rng, l)});\n"
            r = rng.random()
            if r < .15:
                body += f"    use({l});\n"  # live after the call
            elif r < .25:
                body += f"    {l} = 2.0f;\n"
            elif r < .3:
                body += "    if (a) {\n        other(1);\n    }\n"
            elif r < .35:
                body += "    while (b) {\n        other(2);\n    }\n"
            elif r < .4:
                body += f"    if (a) {{\n        use({l});\n    }}\n"
    src = f"void func(s32 a, s32 b) {{\n{decl}{body}}}\n"
    r = rng.random()
    if r < .06:
        src = src.replace("f32 f_0;", "volatile f32 f_0;", 1)
    elif r < .1:
        src = src.replace("    f_0 = ", "    f_0 = 1.0f; // note\n    f_0 = ", 1)
    elif r < .14:
        src = src.replace("f_0)", "f_0, f_0)", 1)
    elif r < .18:
        src = src.replace("f32 f_0;", "f32 f_0;\n    f32 f_0;", 1)
    elif r < .22:
        src = src.replace("f32 f_0;", "f32 f_0, f_9;", 1)
    elif r < .26:
        src = src.replace("    f32 f_0;\n", "    f32 f_0;\n    f32 *p;\n", 1).replace("use(", "use(&f_0, ", 1)
    elif r < .3:
        src = src.replace("other(1);", "s.f_0 = 1;", 1)
    elif r < .34:
        src = src.replace("    f_0 = ", "    f_0 =\n        ", 1)
    elif r < .37:
        src = src.replace("func(", "func_other(", 1)
    elif r < .4:
        src = "#define f_0 g_0\n" + src
    elif r < .42:
        src = src.replace("\n    f32", "\n    asm(\"nop\");\n    f32", 1)
    elif r < .44:
        src = src.replace("{\n    f32", "{\n    goto end;\n    f32", 1).replace("}\n", "end:\n    ;\n}\n", 1)
    return src


def header(rng):
    return rng.choice(["", "", "", "", "typedef volatile float f32;\n", "#define f32 float\n", "typedef float f32;\n", "#undef f32\n"])


def args_(rng):
    return [function(rng), rng.choice(["func"] * 20 + ["nope"]), header(rng)]


FUNCTIONS = {"float_literal_call_inline.variants": args_}
