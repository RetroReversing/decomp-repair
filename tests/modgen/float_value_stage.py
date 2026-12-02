"""Generators for float_value_stage (tests/module_diff.py): float expressions bound for an integer store or a call argument."""
import random

LHS = ["G", "arr[i]", "p->vol", "*q", "s.x", "H[2].y"]
EXPR = ["TABLE[i].vol * (1000.0f - d) / 1000.0f", "a * 2.0f", "x + 0.5f", "d - 1.0f * e", "1.5f / d", "a * 2.0", "a * 2.0f + 1.5", "foo(1) * 2.0f", "a * 2.0f, b", "a ? 1.0f * b : c",
        "x * 3", "a * .5f", "a*2.f", "a->b * 1e3f", "a++ * 2.0f", "(a) * 2.0f", "-a * 2.0f", "a * (f32)b * 2.0f", "a * (double)b * 2.0f", "a * f64v * 2.0f", "p -> q * 2.0f"]
CALLEES = ["f", "go", "if", "return", "while", "sizeof", "set_vol"]


def statement(rng):
    e = rng.choice(EXPR)
    lead = rng.choice(["    ", "\t", "  ", ""])
    k = rng.random()
    if k < .4:
        return f"{lead}{rng.choice(LHS)} = {e};"
    if k < .55:
        return f"{lead}{rng.choice(['v', 'fl', 'g'])} = {e};"
    others = ", ".join(rng.choice(["6", "id", "bar(2)", "x = 3", "y++", "z"]) for _ in range(rng.randint(0, 2)))
    args = [e] + ([others] if others else [])
    rng.shuffle(args)
    sep = rng.choice([", ", ",", " , "])
    return f"{lead}{rng.choice(CALLEES)}({sep.join(args)});"


def args(rng):
    decls = rng.choice(["    f32 v;\n", "    float fl;\n", "    f32 v, g;\n", "", "    f32 staged_value;\n"])
    body = rng.choice(["\n", "\n", " ", "\n\n"]).join(statement(rng) for _ in range(rng.randint(0, 4)))
    pre = rng.choice(["", "", "    volatile int w;\n", "    asm(\"nop\");\n"])
    f32 = "    f32 unused;\n" if rng.random() < .85 else ""
    src = f"void f(f32 a) {{\n{decls}{f32}{pre}{body}\n}}\n"
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"float_value_stage.variants": args}
