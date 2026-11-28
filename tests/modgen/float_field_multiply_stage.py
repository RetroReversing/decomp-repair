"""Generators for float_field_multiply_stage (tests/module_diff.py): arms storing `M2C_FIELD(p, f32 *, o) = M2C_FIELD(p, f32 *, k) * x * c;`."""

HEADERS = ["#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))", "", "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\ntypedef volatile float f32;",
           "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n#define x 3", "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n#undef f32"]
ASMS = ["lwc1 $f0, 4($a0)\nmul.s $f0, $f0, $f2\n", "lwc1 $f0, 4($a0)\n", "mul.s $f0, $f0, $f2", "nop", ""]


def arm(rng, pad):
    p = rng.choice(["p", "p", "q"])
    o, k = rng.choice(["8", "0x8", "12"]), rng.choice(["4", "4", "0x10"])
    x = rng.choice(["x", "x", "y"])
    c = rng.choice(["0.35f", "0.5f", "-1.0F", "2.f", "3", "1.5"])
    line = f"{pad}M2C_FIELD({p}, f32 *, {o}) = M2C_FIELD({p}, f32 *, {k}) * {x} * {c};"
    if rng.random() < .05:
        line += " // note"
    return line


def args(rng):
    pad = rng.choice(["        ", "\t\t", "    "])
    arms = "\n    } else {\n".join(arm(rng, pad) for _ in range(rng.randint(1, 3)))
    decls = "".join(f"    f32 {v};\n" for v in ["x", "y"] if rng.random() < .9)
    if rng.random() < .1:
        decls += "    f32 x;\n"
    mid = rng.choice(["", "", "    volatile int z;\n", "#if 1\n"])
    src = f"void f(char *p, int flag) {{\n{decls}{mid}    if (flag) {{\n{arms}\n    }}\n}}\n"
    name = rng.choice(["f"] * 19 + ["g"])
    return [src, name, rng.choice(ASMS[:1] * 6 + ASMS), rng.choice(HEADERS[:1] * 8 + HEADERS)]


FUNCTIONS = {"float_field_multiply_stage.variants": args}
