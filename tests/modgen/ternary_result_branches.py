"""Generators for ternary_result_branches (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    body = []
    for _ in range(rng.randint(1, 4)):
        lv = rng.choice(["G", "gMenu.cursor", "p->count", "arr[2]", "arr[i + 1]", "x", "a.b->c[3]"])
        cond = rng.choice(["G >= 5", "(G >= 5)", "a < b", "x == 0", "(a)", "!f", "((a < b) && (c))", "a && b", "(a) && (b)", "a != b", "f(x) > 2", "(a < (b)", "a >= 3 || b"])
        a = rng.choice(["5", "G + n", "x[1]", "(y)", "f(1, 2)", "(a", "-1"])
        b = rng.choice(["G + n", "0", "x[2]", "z", "g(h)", "b)"])
        ind = rng.choice(["    ", "\t", ""])
        sp = rng.choice(["", " "])
        body.append(f"{ind}{lv} = {cond}{sp}?{sp}{a}{sp}:{sp}{b};{rng.choice(['', ' '])}")
        if rng.random() < .2:
            body.append(rng.choice(["x = a ? b ? 1 : 2 : 3;", "y = c ? 1 : 2 ? 3 : 4;", "z = 1;", "{ int q; }"]))
    if rng.random() < .3:
        body.insert(0, rng.choice(["volatile s32 G;", "u8 x;", "float  x ;", "unsigned short x;", "s32 G;", "f32 x,y;", "double x;"]))
    if rng.random() < .1:
        body.append(rng.choice(["chosen = 1;", "chosen_2 = 1;"]))
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"ternary_result_branches.variants": variants}
