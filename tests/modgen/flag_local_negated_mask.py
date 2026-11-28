"""Generators for flag_local_negated_mask (tests/module_diff.py): `x &= -(a < b);` and near misses."""
from . import common

EXPRS = ["a < b", "x == 3", "(a < b)", "f(a) >= g(b)", "a < b && c", "a ? b : c", "a < b < c", "a", "y = 3 < z", "a[i] != b[j]", "a < b, c", "i++ < 4", "(a + 1) > (b)"]


def variants(rng):
    lines = ["void f(int a, int b) {"]
    for _ in range(rng.randint(1, 4)):
        lhs = rng.choice(["mask", "x", "a0->flags", "v", "arr[2]"])
        lines.append(f"    {lhs}{rng.choice([' ', ''])}&={rng.choice([' ', ''])}-{rng.choice([' ', ''])}({rng.choice(EXPRS)}){rng.choice([';', ' ;', ';', ''])}")
        if rng.random() < .3:
            lines.append(common.c_text(rng, 3))
    if rng.random() < .15:
        lines.append(rng.choice(["    int flag;", "    s32 flag2 = 1;", "    // flag"]))
    lines.append("}")
    src = "\n".join(lines) + "\n"
    if rng.random() < .05:
        src = src.replace("{\n", "{\n#if 1\n", 1)
    return [src, rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"flag_local_negated_mask.variants": variants}
