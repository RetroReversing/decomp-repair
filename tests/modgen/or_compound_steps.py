"""Generators for or_compound_steps.variants: assignments and declarations of a top-level `|` of two shifts."""

OPERANDS = ["(a << 8)", "(b << 16)", "a << 8", "b << 16", "((c << 24))", "(d)", "e", "(f[1] << 8)", "(g(1, 2) << 4)", "((a) << (n))",
            "(x >> 3)", "((p & 0xFF) << 8)", "(h << 8) | (i << 4)"]
TYPES = ["u32 ", "s32 ", "unsigned int ", "register int ", "u8 ", "unsigned ", "long ", "int *", "u16 * ", "signed char "]


def line(rng):
    var = rng.choice(["v", "w", "key", "val"])
    a, b = rng.choice(OPERANDS), rng.choice(OPERANDS)
    if rng.random() < .15:
        a = a.replace("<<", "<<=" if rng.random() < .2 else "<<")
    op = rng.choice(["|"] * 12 + ["||", "|=", " | ", "^"])
    expr = f"{a} {op} {b}"
    if rng.random() < .08:
        expr = f"{var} {op} {b}"
    if rng.random() < .05:
        expr = expr + " |"
    ty = rng.choice([""] * 5 + TYPES)
    eq = rng.choice(["="] * 12 + ["=="])
    indent = rng.choice(["    ", "    ", "\t", ""])
    return f"{indent}{ty}{var} {eq} {expr};" + rng.choice(["\n", "\n", "  \n", " // c\n"])


def source(rng):
    lines = []
    for _ in range(rng.randint(1, 5)):
        lines.append(line(rng))
        if rng.random() < .3:
            lines.append(rng.choice(["    u32 other;\n", "    s32 t[4];\n", "    int z = 5;\n", "    foo();\n", "    u8 *q = p;\n", "    char c, d;\n"]))
    return "void f(void) {\n" + "".join(lines) + "}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"]), rng.choice(["", "#define X 1\n"])]


FUNCTIONS = {"or_compound_steps.variants": args}
