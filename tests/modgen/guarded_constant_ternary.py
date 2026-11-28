"""Generators for guarded_constant_ternary (tests/module_diff.py): `V = A; if (C) { V = B; }` sites among near misses."""
from . import common

LITS = ["0.4f", "0.1f", "1", "0", "-1", "(-2)", "0x10", "0x10U", "3.5", ".5f", "1e3f", "2.", "10u", "7L", "x"]
CONDS = ["!(x <= 0.0002f) | !(x >= (-0.0002f))", "a < b", "f(a, (b))", "a = b", "i++ > 0", "t > 1", "a == b", "p->q != 0", "(a) && (b)", "a <= b"]


def site(rng, i):
    var = rng.choice(["t", "v", "temp_f0"]) + str(i)
    a = rng.choice(LITS if rng.random() < .15 else LITS[:-1])
    b = rng.choice(LITS if rng.random() < .15 else LITS[:-1])
    cond = rng.choice(CONDS if rng.random() < .3 else CONDS[:2] + [CONDS[0]] + CONDS[6:])
    if rng.random() < .1:
        cond += " && " + var + " > 1"
    ind = rng.choice(["    ", "  ", ""])
    br = rng.choice(["{ {V} = {B}; }", "{\n        {V} = {B};\n    }", "{V} = {B};", "{V} = {B};", "{ {V} = {B}; }"])
    body = br.replace("{V}", var if rng.random() < .96 else "other").replace("{B}", b)
    tail = rng.choice(["", "", "", " else { z = 1; }", "\n    else z = 2;"])
    return f"{ind}{var} = {a};{rng.choice(['', ' ', '  '])}\n{ind}if{rng.choice([' ', ''])}({cond}) {body}{tail}"


def source(rng):
    body = "\n    ".join(site(rng, i) for i in range(rng.randint(1, 3)))
    return "void f(f32 x) {\n    " + body + "\n    " + (common.c_text(rng, 2) if rng.random() < .1 else "g(t0);") + "\n}\n"


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"guarded_constant_ternary.variants": variants}
