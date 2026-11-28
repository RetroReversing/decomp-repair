"""Generators for loop_counter_own (tests/module_diff.py): an integer local used as a loop counter and again in switch arms."""

TYPES = ["s32", "u32", "int", "unsigned int", "s16", "u8", "s32", "u32"]


def after(rng, v):
    arms = []
    for k in range(rng.randint(1, 3)):
        stmt = rng.choice([f"{v} = (u32)b >> 5;", f"{v} = {k};", f"{v} = {v} + 1;", f"use({v});", f"{v} == 2;", f"p->a = {v};", f"{v} = x;"])
        arms.append(f"case {k}: {stmt} break;")
    arms.append(rng.choice(["default: " + rng.choice([f"{v} = 0;", f"foo({v});"]) + " break;", ""]))
    return "switch (b) { " + " ".join(arms) + " }"


def source(rng):
    v = rng.choice(["kt", "i", "j"])
    ty = rng.choice(TYPES)
    loop = rng.choice([f"for ({v} = 0; {v} < p->n; {v}++) {{}}", f"for ({v} = 1; {v} < 4; {v}++) {{ q[{v}] = 0; }}", f"for ({v} = 0; {v} < 3; {v}++) q[{v}] = 1;"])
    pre = rng.choice(["", "", "", "", "", f"{v} = 5;", f"foo(&{v});", "goto out;"])
    tail = rng.choice([after(rng, v), after(rng, v), after(rng, v), f"{v} = 3;", f"return {v};", ""])
    return f"void f(int b, int x) {{\n    {ty} {v};\n    {pre}\n    {loop}\n    {tail}\n}}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"loop_counter_own.variants": args}
