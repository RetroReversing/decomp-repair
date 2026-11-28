"""Generators for store_guard_scope (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def guard(rng):
    cond = rng.choice(["!fixed", "v < s", "v - s >= limit", "(a) && (b)", "x"])
    store = rng.choice(["s = v;", "dst = v;", "*p = 3;", "y++;", "g(1);", "return;", "break;", "a[i] = b[i];", "s=v;"])
    sp = rng.choice([" ", ""])
    out = f"if ({cond}){sp}{store}"
    r = rng.random()
    if r < .08:
        out += " else q = 1;"
    elif r < .12:
        out += "\n    else { q = 2; }"
    return out


def variants(rng):
    ind = rng.choice(["    ", "\t", "  "])
    body = []
    for _ in range(rng.randint(1, 4)):
        g = guard(rng)
        r = rng.random()
        if r < .55:
            body.append(ind + g)
        elif r < .65:
            body.append(ind + rng.choice(["for (i = 0; i < n; i++) {", "while (n--) {", "do {", "while (n)", "for (;;)"]))
            body.append(ind + "    " + g)
            if rng.random() < .8:
                body.append(ind + "}")
        elif r < .75:
            body.append(ind + "else " + g)
        elif r < .85:
            body.append(ind + "{")
            body.append(ind + "    " + g)
            body.append(ind + "}")
        elif r < .92:
            body.append(ind + "x = 1; " + g)
        else:
            body.append(ind + "if (a) {\n" + ind + "    " + g + "\n" + ind + "}")
    if rng.random() < .08:
        body.append(rng.choice(["volatile int v;", "goto out;", "asm(\"nop\");"]))
    if rng.random() < .08:
        body.append(common.c_text(rng, 5))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"store_guard_scope.variants": variants}
