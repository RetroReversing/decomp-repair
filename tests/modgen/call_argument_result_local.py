"""Generators for call_argument_result_local (tests/module_diff.py): `G = (f(A) + 7) & ~7;` statements with argument shapes, other calls, assignments."""

ARGS = ["(H + 7) & ~7", "H", "7", "x + y", "g(1)", "a, b", "(s32)H", "*p", "\"s\"", "0x10", "H + 7", "arr[i + 1]", "u8"]
EXPRS = ["(f({a}) + 7) & ~7", "f({a})", "f({a}) + 1", "f({a}) ? 1 : 2", "f({a}) + h()", "f({a}), 3", "(s32)f(1, {a})", "if (f({a}))", "sizeof(f({a}))", "f({a}) = 2", "f({a}) + x++"]
LHS = ["G", "arr[3]", "x", "G[i]", "p->q"]


def source(rng, name):
    lines = []
    for _ in range(rng.randint(1, 4)):
        lines.append("    " + rng.choice(LHS) + rng.choice([" = ", " = ", "=", " == "]) + rng.choice(EXPRS).format(a=rng.choice(ARGS)) + ";")
    decl = rng.choice(["", "s32 G;\n", "extern u16 G;\n", "static unsigned  char G;\n", "extern s32 G[4];\n"])
    pre = rng.choice(["", "", "", "    temp = 1;\n", "    asm(\"nop\");\n", "#define X 1\n"])
    return f"{decl}void {name}(void) {{\n{pre}" + "\n".join(lines) + "\n}\n"


def args(rng):
    name = rng.choice(["f2"] * 9 + ["Foo::bar"])
    return [source(rng, name if rng.random() < .95 else "g"), name]


FUNCTIONS = {"call_argument_result_local.variants": args}
