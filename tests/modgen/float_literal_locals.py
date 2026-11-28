"""Generators for float_literal_locals (tests/module_diff.py): a call followed by stores of float literals."""
from . import common

LITS = ["1.0f", "0.0f", "-1.0f", "2.5f", "1.e5f", "3.f", "1.0e+5f", "-0.5E-3f", "1.0", "7"]
FIELDS = ["p->f4", "p->f6C", "p->f70", "q->x", "g[3]", "D_80001000", "*r"]


def variants(rng):
    pool = rng.sample(LITS, rng.randint(1, 4))
    lines = []
    ind = rng.choice(["  ", "    ", "\t"])
    for _ in range(rng.randint(0, 3)):
        lines.append(ind + rng.choice(["x = 1;", "a = b + c;", "if (x) y = 2;"]))
    call = rng.choice(["f(p)", "func_80001000(p, 1)", "init (a, b)", "if (x)", "return g(1)"])
    lhs = rng.choice(["", "", "r = ", "p->res = ", " = "])
    lines.append(f"{ind}{lhs}{call};{rng.choice(['', ' '])}")
    for _ in range(rng.randint(0, 8)):
        lines.append(f"{ind}{rng.choice(FIELDS)} = {rng.choice(pool)};{rng.choice(['', ' '])}")
        if rng.random() < .1:
            lines.append(ind + rng.choice(["x = 3;", "{", "}", "return;", "// c", "foo(1);", "while (1) a = 1.0f;"]))
    if rng.random() < .1:
        lines.insert(rng.randint(0, len(lines)), f"{ind}f32 lit_1p0;")
    src = "void fn(void) {\n" + "\n".join(lines) + "\n}\n" if rng.random() < .93 else "void fn(void) " + "\n".join(lines)
    if rng.random() < .1:
        src = common.c_text(rng, 3) + src
    return [src, rng.choice(["fn"] * 9 + ["zz"])]


FUNCTIONS = {"float_literal_locals.variants": variants}
