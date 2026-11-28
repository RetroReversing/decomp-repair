"""Generators for store_reload_volatile (tests/module_diff.py): `L = e;` followed by `V = L;`."""
from . import common


def pair(rng, ind):
    lv = rng.choice(["((Rec *) e)->value", "p->x", "*q", "*(int *) 8", "s.f", "a->b->c", "*p", "arr [ 1 ]", "p -> y"])
    again = lv if rng.random() < .75 else rng.choice([lv.replace(" ", ""), lv + " + 1", "other->x"])
    if rng.random() < .1:
        lv = "volatile " + lv
    sep = rng.choice(["\n", "\n", "\n\n", " \n"])
    ind2 = ind if rng.random() < .85 else ind + " "
    return f"{ind}{lv} {rng.choice(['=', '=', '=='])} {rng.choice(['arg0', 'x + 1', '0'])};{sep}{ind2}{rng.choice(['v', 'temp_v0'])} = {again};\n"


def variants(rng):
    ind = rng.choice(["    ", "  ", "\t"])
    body = "".join(pair(rng, ind) if rng.random() < .7 else common.c_text(rng, 5) + "\n" for _ in range(rng.randint(1, 4)))
    if rng.random() < .1:
        body += rng.choice(["asm(\"nop\");\n", "#if 1\n"])
    pre = rng.choice(["", "int g;\n"])
    return [pre + "void f(Rec *e) {\n" + body + "}\n" + rng.choice(["", "void h(void) { }\n"]), rng.choice(["f"] * 9 + ["zz"])]


FUNCTIONS = {"store_reload_volatile.variants": variants}
