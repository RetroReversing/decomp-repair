"""Generators for eq_or_ne_switch (tests/module_diff.py)."""
VARS = ["v", "arg0", "temp_v0", "a->b", "x[2]", "p.q", "s->t>u"]
NUMS = ["1", "2", "0x10", "0X1f", "16", "-1", "-0x4", "0", "00", "3", "5", "6", "0x20", "9", "07"]
BODIES = ["foo();", "x = 1;", "if (y) {\n        z();\n    }", "", "break;", "for (;;) { a(); }", "    nested();", "w = 2;\n\n    v = 3;"]


def cond(rng):
    v = rng.choice(VARS)
    a = rng.choice(NUMS[:-1] if rng.random() < .95 else NUMS)
    b = rng.choice(NUMS[:-1]) if rng.random() < .8 else a
    if rng.random() < .5:
        return f"({v} == {a}) || ({v} != {b})"
    if rng.random() < .1:
        return f"({v} == {a}) || ({rng.choice(VARS)} != {b})"
    return f"({v} != {b}) || ({v} == {a})"


def block(rng, indent):
    return "\n".join(indent + "    " + l for l in rng.choice(BODIES).split("\n")) + "\n"


def variants(rng):
    out = "void f(void) {\n"
    for _ in range(rng.randint(0, 3)):
        indent = rng.choice(["    ", "    ", "", "\t"])
        head = f"{indent}if ({cond(rng)}) {{" + rng.choice(["", "", " "]) + "\n"
        if rng.random() < .3:
            head = f"{indent}if (q) {{\n{indent}    a();\n{indent}}} else if ({cond(rng)}) {{\n"
        mid = rng.choice([f"{indent}}} else {{\n", f"{indent}}} else {{\n", f"{indent}}}  else{{\n", f"{indent}}}\n"])
        tail = rng.choice([f"{indent}}}\n", f"{indent}}}\n", ""])
        out += head + block(rng, indent) + mid + block(rng, indent) + tail
    return [out + rng.choice(["}\n", ""]), "f"]


FUNCTIONS = {"eq_or_ne_switch.variants": variants}
