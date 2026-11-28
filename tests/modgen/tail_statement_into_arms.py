"""Generators for tail_statement_into_arms (tests/module_diff.py): if/else followed by a closing statement."""
from . import common

TAILS = ["x = 3;", "g(a);", "y += z;", "return;", "break;", "if (q) { r(); }", "x = y ? 1 : 2;", "count++;", "goto end;", "else_v = 1;"]


def variants(rng):
    lines = ["int f(int a) {", "    int x;"]
    for _ in range(rng.randint(1, 3)):
        head = rng.choice(["if (a)", "if (a > 1)", "if(a == f(2))", "if (a) /* c */", "else if (a < 0)", "if (a)\n"])
        lines.append(f"    {head} {{")
        lines.append(f"        {rng.choice(['p();', 'x = 1;', ''])}")
        lines.append("    }" + rng.choice([" else {", "\nelse {", " else if (b) {", " else{"]))
        lines.append(f"        {rng.choice(['q();', 'x = 2;', ''])}")
        lines.append("    }")
        if rng.random() < .8:
            lines.append(f"    {rng.choice(TAILS)}")
        if rng.random() < .5:
            lines.append("    }")
        if rng.random() < .3:
            lines.append(common.c_text(rng, 3))
    lines.append("}")
    src = "\n".join(lines) + "\n"
    if rng.random() < .1:
        src = "// if (a) {\n" + src
    return [src, rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"tail_statement_into_arms.variants": variants}
