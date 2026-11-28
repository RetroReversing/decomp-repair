"""Generators for guarded_range_switch (tests/module_diff.py): m2c's guarded `if (v < a) {..} else { if (v < b) {..} }` range trees."""
NAME = "run"

ARMS = ["foo();", "x = 1;\n        y = 2;", "bar(side);", "\n        z++;\n", "if (a) { b(); }", "x = 2; break;", "/* break */ q();"]


def tree(rng, indent, var, guard):
    a = rng.choice([1, 2, 2, 3, 0, 5])
    b = a + rng.choice([2, 2, 1, 14, 0])
    arm1, arm2 = rng.choice(ARMS), rng.choice(ARMS)
    braces = rng.random() < .75
    cond = f"({guard}) && ({var} >= 0)" if guard else f"{var} >= 0"
    if rng.random() < .1:
        cond = f"{guard} && ({var} >= 0)" if guard else f"{var} > 0"
    i2 = indent + "    "
    if braces:
        els = f"{i2}}} else {{\n{i2}    if ({var} < {b}) {{\n{i2}        {arm2}\n{i2}    }}\n{i2}}}\n"
    else:
        els = f"{i2}}} else\n{i2}    if ({var} < {b}) {{\n{i2}        {arm2}\n{i2}    }}\n"
    tail = rng.choice(["", "", "", f"{i2}w = 1;\n"])
    return f"{indent}if ({cond}) {{\n{i2}if ({var} < {a}) {{\n{i2}    {arm1}\n{els}{tail}{indent}}}\n"


def variants(rng):
    parts = []
    for _ in range(rng.randint(1, 3)):
        indent = rng.choice(["  ", "  ", "    ", ""])
        var = rng.choice(["side", "kind", "i"])
        guard = rng.choice(["", "", "kind == 0x12F", "a < b && c"])
        parts.append(tree(rng, indent, var, guard))
        if rng.random() < .3:
            parts.append(f"{indent}x = 3;\n")
    src = f"void {NAME}(int side)\n{{\n" + "".join(parts) + "}\n"
    return [src, NAME]


FUNCTIONS = {"guarded_range_switch.variants": variants}
