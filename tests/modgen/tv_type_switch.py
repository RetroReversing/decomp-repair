"""Generators for tv_type_switch (tests/module_diff.py)."""
from . import common


def arm(rng, shared):
    stmts = list(shared)
    for _ in range(rng.randint(0, 2)):
        stmts.append(rng.choice(["x = y;", "z = 1;", "w  =  2 ;", "use(x);", "y = 0;"]))
    if rng.random() < .05:
        stmts.append(rng.choice(["break;", "continue;", "if (a) { b = 1; }", "case 1:"]))
    return stmts


def variants(rng):
    cond = rng.choice(["osTvType", "osTvType", "osTvType != 0", "osTvType == 0", "!osTvType", "! osTvType", "osTvType == 1", "x", "osTvType ==0 ", "(osTvType)"])
    shared = [rng.choice(["y = 0;", "q = 3;"])] if rng.random() < .6 else []
    a, b = arm(rng, shared), arm(rng, shared)
    ind = rng.choice(["  ", "    ", "\t"])
    nl = rng.choice(["\n", "\n", " "])
    def block(stmts):
        return "{" + nl + nl.join(ind * 2 + s for s in stmts) + nl + ind + "}"
    kind = rng.random()
    if kind < .75:
        stmt = f"if ({cond}) " + block(a) + (" else " + block(b) if rng.random() < .8 else "")
    elif kind < .9:
        stmt = f"if ({cond}) {a[0] if a else 'x = 1;'} else {b[0] if b else 'y = 2;'}"
    else:
        stmt = f"if ({cond}) " + block(a) + " else if (c) " + block(b)
    body = ind + "x = 0;" + nl + ind + stmt + nl + ind + "use(x, y);"
    if rng.random() < .3:
        body += nl + ind + rng.choice(["if (osTvType) { y = 1; }", "if (osTvType == 1) y = 4;", "}"])
    if rng.random() < .1:
        body = common.c_text(rng, 2) + body
    return [f"void setup(void)\n{{\n{body}\n}}\n", "setup" if rng.random() < .95 else "none", ""]


FUNCTIONS = {"tv_type_switch.variants": variants}
