"""Generators for staged_float_negation (tests/module_diff.py): the explicit-else float negation, with the safety checks broken one at a time."""
ASM = "c.lt.s $f0, $f4\nbc1t .L1\nneg.s $f6, $f4\nmov.s $f6, $f4\n"


def source(rng):
    x, y = rng.sample(["x", "y", "a", "t", "val"], 2)
    decls = f"    f32 {x};\n    f32 {y};\n"
    r = rng.random()
    if r < .05:
        decls = decls.replace(f"f32 {x}", f"volatile f32 {x}")
    elif r < .1:
        decls = f"    f32 {x}, {y};\n"
    elif r < .14:
        decls += f"    f32 {x};\n"
    elif r < .18:
        decls = f"    f32 {x};\n"
    elif r < .21:
        decls += f"    s->{x} = 1;\n"
    elif r < .25:
        decls += "    f32 repair_float_select;\n"
    sel = rng.choice([f"{y} = -{x};\n    if ({x} > 0.0f) {{\n        {y} = {x};\n    }}\n"] * 6
                     + [f"{y} = - {x}; \n    if ({x} > 0.0F) {{ {y} = {x}; }} else {{ {y} = 0; }}\n",
                        f"{y} = -{x};\n    if ({x} > 0.0f) {{ {y} = {x}; }} /* c */\n",
                        f"{y} = -{x};\n    if ({x} > 0.0f) {{ {y} = {x}; }}\n    else {{ g(); }}\n",
                        f"{x} = -{x};\n    if ({x} > 0.0f) {{ {x} = {x}; }}\n"])
    two = sel + "    g();\n    " + sel if rng.random() < .15 else sel
    pre = rng.choice(["", "", "", "#define f32 float\n", "typedef volatile float f32;\n", "typedef float f32;\n", "#define repair_float_select 1\n"])
    return pre + "void f(void) {\n" + decls + "    " + two + "    consume(" + y + ");\n}" + rng.choice(["", "\n"])


def variants(rng):
    asm = ASM
    r = rng.random()
    if r < .06:
        asm = asm.replace("bc1t", "bc1f")
    elif r < .1:
        asm = asm.replace("mov.s", "mov.d")
    elif r < .13:
        asm = ""
    header = rng.choice(["", "", "", "typedef volatile float f32;", "#define f32 float", "repair_float_select", "typedef float f32;"])
    return [source(rng), rng.choice(["f"] * 9 + ["g"]), asm, header]


FUNCTIONS = {"staged_float_negation.variants": variants}
