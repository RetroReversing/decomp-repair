"""Generators for inverted_clamp_store_arms (tests/module_diff.py): `if (t > K) { v = C; } else { v = t << 15; } p->f = v;` clamps."""
from . import common

OPS = [">", "<", ">=", "<=", "==", "!="]
DESTS = ["p->f", "obj->val", "*((s16 *) (a + 4))", "buf[3]", "q->a->b", "x", "*((s32 *)(a))", "arr[i + 1]"]


def clamp(rng, v):
    ind = rng.choice(["    ", "\t", "  "])
    t, k = rng.choice(["t", "temp_v0", "arg1"]), rng.choice(["0x7FFF", "100", "-5", "limit"])
    a, b = rng.choice(["0x7FFF", "C", "0"]), rng.choice(["t << 15", "temp_v0 >> 2", "arg1 * 3"])
    if rng.random() < .1:
        v2 = "w"
    else:
        v2 = v
    style = rng.random()
    if style < .7:
        s = f"\n{ind}if ({t} {rng.choice(OPS)} {k}) {{ {v} = {a}; }} else {{ {v2} = {b}; }}"
    else:
        s = f"\n{ind}if ({t} {rng.choice(OPS)} {k}) {{\n{ind}    {v} = {a};\n{ind}}}\n{ind}else {{\n{ind}    {v2} = {b};\n{ind}}}"
    store = rng.choice(["", " ", "\n" + ind, "\n" + ind + "{ ", " {"])
    d = rng.choice(DESTS) if rng.random() < .93 else "x(y)"
    use = f"{d} = {v if rng.random() < .93 else 'zz'};"
    return s + store + use


def variants(rng):
    lines = []
    for _ in range(rng.randint(1, 3)):
        lines.append(clamp(rng, rng.choice(["v", "val", "temp_a0"])))
        if rng.random() < .3:
            lines.append("\n    " + rng.choice(["return v;", "foo(val);", "x = temp_a0 + 1;", "y = 2;"]))
        if rng.random() < .2:
            lines.append("\n" + common.c_text(rng, 4))
    body = "".join(lines)
    return [f"void func_80001000(s32 arg0) {{{body}\n}}\n", rng.choice(["func_80001000"] * 9 + ["missing"])]


FUNCTIONS = {"inverted_clamp_store_arms.variants": variants}
