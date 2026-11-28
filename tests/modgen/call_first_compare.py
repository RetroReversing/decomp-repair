"""Generators for call_first_compare (tests/module_diff.py): `if (x < f(y))` and neighbours."""
from . import common

OPS = ["<", ">", "<=", ">=", "==", "!="]
LEFTS = ["a", "a0->x", "x + 1", "arr[i]", "k++", "n = 3", "g(1)", "  ", "(a)", "a && b", "a ? b : c", "u8 v"]
RIGHTS = ["f(b)", "func_80001000(a, 2)", "sizeof(x)", "M2C_FIELD(p, s32 *, 4)", "foo(1) + 2", "b", "(f(b))", "h(x) < 3", "x[g(1)]", "a, f(1)"]


def variants(rng):
    lines = ["void f(void) {"]
    for _ in range(rng.randint(1, 3)):
        cond = f"{rng.choice(LEFTS)} {rng.choice(OPS)} {rng.choice(RIGHTS)}"
        if rng.random() < .15:
            cond += f" {rng.choice(OPS)} 3"
        lines.append(f"    {rng.choice(['if', 'if', 'while', 'if '])} ({cond}) {{ q(); }}")
        if rng.random() < .3:
            lines.append(common.c_text(rng, 3))
    lines.append("}")
    if rng.random() < .1:
        lines[1] = "#if 1\n" + lines[1]
    return ["\n".join(lines) + "\n", rng.choice(["f"] * 9 + ["g"]), ""]


FUNCTIONS = {"call_first_compare.variants": variants}
