"""Generators for copyback_float_negation (tests/module_diff.py): the test's select-and-copy-back shape, with the safety checks broken one at a time."""

ASM = "c.lt.s $f0, $f4\nbc1t .L1\nmov.s $f6, $f4\nneg.s $f6, $f4\n"


def source(rng):
    x, y = rng.sample(["x", "y", "a", "t", "val"], 2)
    ty = "f32"
    decls = f"    {ty} {x};\n    {ty} {y};\n"
    r = rng.random()
    if r < .05:
        decls = decls.replace(f"{ty} {x}", f"volatile {ty} {x}")
    elif r < .1:
        decls = f"    {ty} {x}, {y};\n"
    elif r < .14:
        decls = decls + f"    {ty} {x};\n"
    elif r < .18:
        decls = f"    {ty} {x};\n"
    elif r < .21:
        decls += f"    s->{x} = 1;\n"
    sel = rng.choice([f"if ({x} > 0.0f) {{\n        {y} = {x};\n    }} else {{\n        {y} = -{x};\n    }}\n    {x} = {y};\n"] * 6
                     + [f"if ({x} > 0.0F){{ {y} = {x}; }} else {{ {y} = - {x}; }} {x} = {y};\n",
                        f"if ({x} > 0.0f) {{ {y} = {x}; /* c */ }} else {{ {y} = -{x}; }}\n    {x} = {y};\n",
                        f"if ({x} > 0.0f) {{ {y} = {x}; }} else {{ {y} = -{x}; }}\n    {y} = {x};\n",
                        f"if ({x} > 0.0f) {{ {x} = {x}; }} else {{ {x} = -{x}; }}\n    {x} = {x};\n"])
    two = sel + "    g();\n    " + sel if rng.random() < .15 else sel
    pre = rng.choice(["", "", "", "#define f32 float\n", "typedef volatile float f32;\n", "typedef float f32;\n", "#undef f32\n"])
    return pre + "void f(void) {\n" + decls + "    " + two + "    consume(" + x + ");\n}" + rng.choice(["", "\n"])


def variants(rng):
    asm = ASM
    r = rng.random()
    if r < .06:
        asm = asm.replace("bc1t", "bc1f")
    elif r < .1:
        asm = asm.replace("mov.s", "mov.d")
    elif r < .13:
        asm = ""
    header = rng.choice(["", "", "", "typedef volatile float f32;", "#define f32 float", "#define q x", "typedef float f32;"])
    return [source(rng), rng.choice(["f"] * 9 + ["g"]), asm, header]


FUNCTIONS = {"copyback_float_negation.variants": variants}
