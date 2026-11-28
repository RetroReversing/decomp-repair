"""Generators for float_cube_square_stage (tests/module_diff.py): `dst = src * src * src;` among f32 locals, with an assembly listing
holding `mul.s` twice (or not), a header that sometimes redefines f32 or names the locals."""
from . import common

NAME = "func_80001234"
LOC = ["x", "y", "cube", "temp_f0", "s", "t"]


def variants(rng):
    n = rng.choice([1, 1, 1, 2, 3])
    decls, lines = [], []
    names = rng.sample(LOC, 6)
    for k in range(n):
        dst, src = names[2 * k % 6], names[(2 * k + 1) % 6]
        if rng.random() < .1:
            dst = src
        elif rng.random() < .1:
            dst, src = rng.choice(LOC), rng.choice(LOC)
        pad = rng.choice(["    ", "    ", "\t", "  "])
        sp = rng.choice([" ", "", "  "])
        lines.append(f"{pad}{dst}{sp}={sp}{src}{sp}*{sp}{src}{sp}*{sp}{src}{sp};\n")
        if rng.random() < .93:
            decls.append(f"    f32 {src};\n")
        if rng.random() < .93 and dst != src:
            decls.append(f"    f32 {dst};\n")
        if rng.random() < .05:
            decls.append(f"    f32 {dst};\n")
    extra = rng.choice(["", "", "", "", "", "", "", "    volatile int q;\n", "    asm(\"nop\");\n", "    foo(x->cube);\n", "    s32 x2, y2;\n"])
    body = "".join(decls) + extra + "".join(lines)
    head = rng.choice(["void %s(void) {", "f32 %s(f32 x) {", "void %s(void)\n{"]) % NAME
    src = rng.choice(["", "", "#define K 1\n"]) + head + "\n" + body + "}\n"
    asm = rng.choice(["mul.s $f0, $f2, $f2\nmul.s $f0, $f0, $f2\n"] * 6 + ["mul.s $f0, $f2, $f2\n", "", None, "mul.s\nmul.s\nmul.s"])
    header = rng.choice([None, "", "", "", "", "", "", "typedef volatile float f32;\n", "#define f32 float\n", "#undef f32\n", "int repair_float_square;\n",
                         "#define x 1\n", "typedef float f32;\n", "#define cube 2\n"])
    args = [src, NAME if rng.random() < .96 else "missing", asm]
    if rng.random() < .8:
        args.append(header)
    return args


FUNCTIONS = {"float_cube_square_stage.variants": variants}
