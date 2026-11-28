"""Generators for loop_goto_form (tests/module_diff.py): do/while loops with calls and f32 literals in the body."""
from . import common

BODIES = ["x = f(x) * 1.5f;", "g(a0, 2.0f);", "y += h() + .5f;", "x = 3;", "x = func_80001(2.f);", "break;", "s32 k;", "f32 t = 1.0f;",
          "if (q) { r(1.0f); }", "p = sinf(x) + 0.25f;", "x = (a ? b : c) + 1.5f; f();"]


def variants(rng):
    lines = ["void f(void) {"]
    for _ in range(rng.randint(1, 3)):
        indent = rng.choice(["    ", "", "\t"])
        head = rng.choice(["do {", "do\n    {", "do{", "do  \n{", "while (1) {", "x = do {"])
        lines.append(indent + head)
        for _ in range(rng.randint(1, 3)):
            lines.append(indent + "    " + rng.choice(BODIES))
        lines.append(indent + "} " + rng.choice(["while (x < 3.0f);", "while(i--);", "while (a && b) ;", "while (1)", "while (f(x));"]))
        if rng.random() < .3:
            lines.append(common.c_text(rng, 3))
    lines.append("}")
    src = "\n".join(lines) + "\n"
    if rng.random() < .15:
        src = src.replace("void f", "loop_top: ;\nvoid f", 1) if rng.random() < .5 else src + "// loop_top_1\n"
    if rng.random() < .05:
        src = src.replace("{\n", "{\n#if 1\n", 1)
    return [src, rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"loop_goto_form.variants": variants}
