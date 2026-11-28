"""Generators for halfword_sign_repairs (tests/module_diff.py): m2c's 16.16 sign product in functions."""
from . import common

NAMES = ["func_80001000", "sign", "f"]


def product(rng):
    test = rng.choice(["a", "(a > b)", "(f(x) + (y))", "x->y", "(p)", "temp_v0", "((a))"])
    k = rng.choice(["1", "1", "1", "2", "", "01", "A"])
    sp = rng.choice(["", " "])
    return f"(({test}{sp}!={sp}0) * -0x{k}0000) | 0x{k if rng.random() < .9 else '3'}0000"


def function(rng, name):
    body = []
    for _ in range(rng.randint(0, 4)):
        body.append(rng.choice(["return {p};", "x = {p};", "  y = ({p});", "f({p});", "/* {p} */", "{c}"]).format(p=product(rng), c=common.c_text(rng, 3)))
    if rng.random() < .1:
        body.append("int __repair_sign;")
    ind = rng.choice(["", "\t", "    "])
    return "s32 %s(s32 a) { int q;\n%s\n}\n" % (name, "\n".join(ind + b for b in body))


def variants(rng):
    name = rng.choice(NAMES)
    parts = [function(rng, n) for n in rng.sample(NAMES, rng.randint(1, 3))]
    if rng.random() < .1:
        parts = [common.c_text(rng, 6)]
    rng.shuffle(parts)
    return ["\n".join(parts), name]


FUNCTIONS = {"halfword_sign_repairs.variants": variants}
