"""Generators for float_square_load_inline (tests/module_diff.py): M2C_FIELD snapshot pairs squared and added."""
from .wave5_l_common import wrap

NAME = "func_80001234"
MACRO = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))"


def make(rng):
    body, pairs = [], rng.randint(1, 3)
    for k in range(pairs):
        body.append("    f32 x%d;" % k)
        body.append("    f32 y%d;" % k)
        if rng.random() < .1:
            body.append("    f32 x%d;" % k)
    for k in range(pairs):
        x, y = "x%d" % k, "y%d" % k
        if rng.random() < .05:
            y = x
        base = rng.choice(["arg0", "arg0", "p"])
        base2 = base if rng.random() < .9 else "q"
        sep = rng.choice(["\n    ", " ", "\n"])
        line = "    %s = M2C_FIELD(%s, f32 *, %d);%s%s = M2C_FIELD(%s, f32 *, %s);%s%s = (%s * %s) + (%s * %s);" % (
            x, base, rng.choice([4, 8, 0x10]), sep, y, base2, rng.choice(["8", "0xC", "12"]), sep, rng.choice(["out", "z", "w"]),
            x, rng.choice([x, x, "q"]), y, y)
        if rng.random() < .08:
            line += " // c"
        if rng.random() < .05:
            line = line.replace(";", "; /* c */", 1)
        body.append(line)
        if rng.random() < .2:
            body.append("    use(%s);" % rng.choice([x, y]))
    where = rng.random()
    extra = rng.choice(["", "", "", "", "typedef volatile float f32;\n", "#undef M2C_FIELD\n", "#define f32 float\n"])
    pre = (MACRO + "\n" + extra) if where < .5 else extra
    header = MACRO if where >= .5 and where < .95 else ""
    src = wrap(rng, NAME, "\n".join(body), pre=pre)
    asm = rng.choice(["lwc1 $f0, 4($a0)\nmul.s $f2, $f0, $f0"] * 8 + ["lwc1 $f0, 4($a0)", "mul.s $f0, $f0, $f0", ""])
    return [src, NAME if rng.random() < .95 else "other", asm, header]


FUNCTIONS = {"float_square_load_inline.variants": make}
