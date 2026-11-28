"""Generators for switch_if_chain (tests/module_diff.py): small switches on a plain value, with braces, defaults, fallthrough and jumps."""
from . import common

VALUES = ["g", "obj->state", "a.b", "tbl[i]", "*p", "x", "f(x)", "(a + b)", "D_80001000", "p -> q", "m[3]"]
CASEV = ["0", "1", "2", "0x10", "-1", "FLAG_A", "K", "- 2", "3"]
BODIES = ["foo();", "x = 1; y = 2;", "return 3;", "if (a) { b(); }", "goto done;", "{ z = 1; }", "", "lbl: x++;", "s = \"case 1: break;\";", "for (;;) { break; }"]


def switch(rng, ind="    "):
    value = rng.choice(VALUES[:6] if rng.random() < .9 else VALUES)
    n = rng.choice([1, 2, 2, 3, 3, 4])
    cases = rng.sample(CASEV, k=min(n, len(CASEV)))
    body = []
    for i, c in enumerate(cases):
        label = f"case {c}:"
        b = rng.choice(BODIES[:6] if rng.random() < .85 else BODIES)
        brk = "break;" if rng.random() < .93 else ""
        if rng.random() < .15:
            body.append(f"{ind}    {label} {{ {b} {brk} }}")
        else:
            body.append(f"{ind}    {label}\n{ind}        {b}\n{ind}        {brk}")
    if rng.random() < .35:
        d = f"{ind}    default:\n{ind}        {rng.choice(BODIES[:4])}\n{ind}        break;"
        if rng.random() < .1:
            body.insert(0, d)
        else:
            body.append(d)
    sp = rng.choice(["", " ", "\n"])
    head = rng.choice(["switch (", "switch(", "switch ( "])
    return f"{ind}{head}{value}){sp}{{\n" + "\n".join(body) + f"\n{ind}}}"


def source(rng):
    parts = []
    for _ in range(rng.randint(1, 3)):
        sw = switch(rng)
        if rng.random() < .1:
            sw = sw.replace("break;", "{ " + switch(rng, "        ").strip() + " break; }", 1)
        parts.append(sw)
    name = rng.choice(["func_80001234", "foo"])
    mid = rng.choice(["", "    /* switch (a) { case 1: x(); break; case 2: y(); break; } */\n", "    // switch (a)\n"])
    return name, f"void {name}(s32 a) {{\n{mid}" + "\n    x = 1;\n".join(parts) + "\n}\n"


def variants(rng):
    name, src = source(rng)
    return [src, name if rng.random() < .96 else "zzz"]


FUNCTIONS = {"switch_if_chain.variants": variants}
